//! Records one screen at its own pixels, with the computer's sound and a microphone.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use recoon_core::mixer::Mixer;
use recoon_core::timeline::Timeline;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{IInspectable, Interface, Result, factory};

use crate::clock::{self, SECOND};
use crate::gpu::Converter;
use crate::sound::{self, Engine, Source};
use crate::writer::{Encoding, Writer};

pub struct Options {
    pub screen: Screen,
    pub output: PathBuf,
    pub fps: u32,
    pub sources: Vec<Source>,
    pub encoding: Encoding,
}

/// A connected display, by its handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen(pub isize);

impl Screen {
    fn item(self) -> Result<GraphicsCaptureItem> {
        unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(HMONITOR(self.0 as *mut _)) }
    }

    /// Width and height in the display's own pixels.
    pub fn pixels(self) -> Result<(u32, u32)> {
        let size = self.item()?.Size()?;
        Ok((size.Width.max(2) as u32, size.Height.max(2) as u32))
    }
}

/// A finished video.
#[derive(Clone, Debug)]
pub struct Recording {
    pub path: PathBuf,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub dropped: u32,
    pub encoding: Encoding,
    pub adapter: String,
    /// Sound frames that came from the computer and from the microphone.
    pub heard: [u64; 2],
}

struct Shared {
    engine: Arc<Mutex<Engine>>,
    /// When to stop, or 0 while recording.
    end: AtomicU64,
    wake: Event,
}

pub struct Recorder {
    shared: Arc<Shared>,
    quiet: Arc<AtomicBool>,
    sounds: Vec<JoinHandle<()>>,
    picture: JoinHandle<std::result::Result<Recording, String>>,
}

impl Recorder {
    /// Returns once the capture runs. `interrupted` is called from another thread when recording
    /// cannot go on, for example because the display went away. `stop` still saves the video.
    pub fn start(options: Options, interrupted: impl Fn() + Send + Sync + 'static) -> std::result::Result<Recorder, String> {
        let engine = Arc::new(Mutex::new(Engine { timeline: Timeline::new(), mixer: Mixer::new(2), heard: [0; 2] }));
        let wake = Event::new().map_err(|e| e.message())?;
        let shared = Arc::new(Shared { engine: engine.clone(), end: AtomicU64::new(0), wake });
        let quiet = Arc::new(AtomicBool::new(false));
        let sources = options.sources.clone();

        let (ready, started) = mpsc::channel();
        let theirs = shared.clone();
        let picture = std::thread::spawn(move || record(options, &theirs, ready, Arc::new(interrupted)));
        match started.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(why),
            Err(_) => return Err(picture.join().map_or("The recorder stopped at once.".into(), |r| r.err().unwrap_or_default())),
        }
        let sounds = sources.into_iter().map(|source| {
            let (engine, quiet) = (engine.clone(), quiet.clone());
            std::thread::spawn(move || sound::listen(source, engine, quiet))
        }).collect();
        Ok(Recorder { shared, quiet, sounds, picture })
    }

    pub fn pause(&self) {
        self.shared.engine.lock().unwrap().timeline.pause(clock::now());
    }

    pub fn resume(&self) {
        self.shared.engine.lock().unwrap().timeline.resume(clock::now());
        self.shared.wake.set();
    }

    /// Seconds in the video so far.
    pub fn elapsed(&self) -> f64 {
        self.shared.engine.lock().unwrap().timeline.elapsed(clock::now()) as f64 / SECOND as f64
    }

    /// Completes the file. This can take a few seconds.
    pub fn stop(self) -> std::result::Result<Recording, String> {
        let end = clock::now();
        self.quiet.store(true, Ordering::Relaxed);
        for sound in self.sounds {
            let _ = sound.join();
        }
        self.shared.end.store(end, Ordering::Relaxed);
        self.shared.wake.set();
        self.picture.join().unwrap_or_else(|_| Err("The recorder stopped by itself.".into()))
    }
}

/// Spreads pictures evenly. The screen may change more often than the video's frame rate, or a
/// little earlier or later than its next picture is due.
struct Pace {
    step: u64,
    next: u64,
}

impl Pace {
    fn new(fps: u32) -> Pace {
        // A little faster than asked, so that a 60.1 Hz screen loses nothing at 60 pictures a second.
        Pace { step: SECOND * 98 / 100 / fps as u64, next: 0 }
    }

    fn is_due(&self, t: u64) -> bool {
        t + self.step / 4 >= self.next
    }

    fn wrote(&mut self, t: u64) {
        self.next = (self.next + self.step).max(t + self.step * 3 / 4);
    }
}

/// The running capture of a screen.
struct Capture {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: IDirect3DDevice,
    size: SizeInt32,
}

const BUFFERS: i32 = 3;

impl Capture {
    fn start(screen: Screen, converter: &Converter, shared: &Arc<Shared>, gone: Arc<AtomicBool>) -> Result<Capture> {
        let device: IDirect3DDevice = unsafe {
            CreateDirect3D11DeviceFromDXGIDevice(&converter.device.cast::<IDXGIDevice>()?)?.cast()?
        };
        let item = screen.item()?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, BUFFERS, size)?;
        let wake = shared.clone();
        pool.FrameArrived(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            wake.wake.set();
            Ok(())
        }))?;
        let wake = shared.clone();
        item.Closed(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            gone.store(true, Ordering::Relaxed);
            wake.wake.set();
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        // Windows 11 can leave out its yellow border. Windows 10 always shows it.
        if let Ok(asked) = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless) {
            let _ = asked.join();
            let _ = session.SetIsBorderRequired(false);
        }
        let _ = session.SetIsCursorCaptureEnabled(true);
        session.StartCapture()?;
        Ok(Capture { item, pool, session, device, size })
    }

    /// Copies the newest screen into the converter and returns the time it was shown.
    fn newest(&mut self, converter: &mut Converter) -> Result<Option<u64>> {
        let mut time = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            let size = frame.ContentSize()?;
            if size != self.size && size.Width > 1 && size.Height > 1 {
                self.size = size;
                frame.Close()?;
                self.pool.Recreate(&self.device, DirectXPixelFormat::B8G8R8A8UIntNormalized, BUFFERS, size)?;
                continue;
            }
            let texture: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
            converter.keep(&texture, (size.Width as u32, size.Height as u32))?;
            time = Some(frame.SystemRelativeTime()?.Duration.max(0) as u64 * 100);
            frame.Close()?;
        }
        Ok(time)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = &self.item;
    }
}

fn record(options: Options, shared: &Arc<Shared>, ready: mpsc::Sender<std::result::Result<(), String>>,
          interrupted: Arc<dyn Fn() + Send + Sync>) -> std::result::Result<Recording, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        timeBeginPeriod(1);
    }
    let gone = Arc::new(AtomicBool::new(false));
    let encoding = options.encoding;
    let begin = || {
        let converter = Converter::new(encoding.width, encoding.height)?;
        let writer = Writer::open(Some(&options.output), encoding, options.fps, !options.sources.is_empty())?;
        let since = clock::now();
        let capture = Capture::start(options.screen, &converter, shared, gone.clone())?;
        Ok::<_, windows::core::Error>((converter, writer, capture, since))
    };
    let (converter, writer, capture, since) = match begin() {
        Ok(parts) => parts,
        Err(e) => {
            let _ = std::fs::remove_file(&options.output);
            let _ = ready.send(Err(e.message()));
            return Err(e.message());
        }
    };
    let _ = ready.send(Ok(()));
    let adapter = crate::gpu::name(&converter.device);

    let mut tape = Tape {
        shared, converter, writer, sound: !options.sources.is_empty(), step: SECOND / options.fps as u64,
        pace: Pace::new(options.fps), last: None, frames: 0, dropped: 0,
    };
    let ran = tape.run(capture, since, &gone);
    if ran.is_err() || gone.load(Ordering::Relaxed) {
        // Someone still has to press stop. Save what there is and tell the app.
        interrupted();
        while shared.end.load(Ordering::Relaxed) == 0 {
            shared.wake.wait(Duration::from_millis(100));
        }
    }
    let (frames, dropped) = (tape.frames, tape.dropped);
    let finished = tape.finish(shared.end.load(Ordering::Relaxed));
    unsafe { timeEndPeriod(1) };
    match finished {
        Ok(Some((length, extra))) => Ok(Recording {
            path: options.output, seconds: length as f64 / SECOND as f64, width: encoding.width, height: encoding.height,
            frames: frames + extra, dropped, encoding, adapter, heard: shared.engine.lock().unwrap().heard,
        }),
        Ok(None) => {
            let _ = std::fs::remove_file(&options.output);
            Err("The screen sent no picture, so nothing was recorded.".into())
        }
        Err(e) => Err(format!("The video could not be written: {}", ran.err().unwrap_or(e).message())),
    }
}

/// The video while it grows.
struct Tape<'a> {
    shared: &'a Shared,
    converter: Converter,
    writer: Writer,
    sound: bool,
    /// The length of one picture.
    step: u64,
    pace: Pace,
    /// The time of the last picture.
    last: Option<u64>,
    frames: u32,
    dropped: u32,
}

/// Pictures that may wait for the encoder before new ones are dropped.
const QUEUE: u64 = 20;

impl Tape<'_> {
    fn run(&mut self, mut capture: Capture, since: u64, gone: &AtomicBool) -> Result<()> {
        // The time of the newest screen, while it is not in the video yet.
        let mut fresh: Option<u64> = None;
        while self.shared.end.load(Ordering::Relaxed) == 0 && !gone.load(Ordering::Relaxed) {
            if let Some(shown) = capture.newest(&mut self.converter)? {
                let shown = shown.max(since);
                self.shared.engine.lock().unwrap().timeline.begin(shown);
                fresh = Some(shown);
            }
            let mut wait = Duration::from_millis(50);
            let (now, shown) = {
                let timeline = &self.shared.engine.lock().unwrap().timeline;
                (timeline.map(clock::now()), fresh.and_then(|t| timeline.map(t)))
            };
            if let Some(now) = now {
                let shown = shown.unwrap_or(now);
                if fresh.is_some() && (self.pace.is_due(shown) || self.pace.is_due(now)) {
                    let t = if self.pace.is_due(shown) { shown } else { now };
                    if self.add(t)? {
                        fresh = None;
                    }
                } else if fresh.is_some() {
                    wait = Duration::from_nanos(self.pace.next.saturating_sub(now)).min(wait);
                } else if self.last.is_some_and(|last| now > last + SECOND) {
                    // A still screen gets one picture a second, so that seeking stays quick.
                    self.add(now)?;
                }
                self.pump_sound(now)?;
            }
            self.collect(false)?;
            if !self.converter.is_idle() {
                wait = wait.min(Converter::SOON);
            }
            self.shared.wake.wait(wait.max(Duration::from_millis(1)));
        }
        Ok(())
    }

    /// Puts the newest screen into the video at `t`. Returns false when the encoder is behind.
    fn add(&mut self, t: u64) -> Result<bool> {
        let t = match self.last {
            Some(last) if t < last + 1000 => return Ok(true),
            _ => t,
        };
        if self.converter.is_full() {
            self.collect(true)?;
        }
        if self.writer.waiting() > QUEUE {
            self.dropped += 1;
            self.pace.wrote(t);
            return Ok(false);
        }
        self.converter.submit(t);
        self.pace.wrote(t);
        self.last = Some(t);
        self.frames += 1;
        Ok(true)
    }

    /// Hands converted pictures to the encoder. With `wait`, at least one if there is one.
    fn collect(&mut self, mut wait: bool) -> Result<()> {
        let writer = &self.writer;
        while self.converter.collect(wait, |t, fill| writer.picture(t, |nv12| fill(nv12)))? {
            wait = false;
        }
        Ok(())
    }

    /// Writes mixed sound, half a second behind, so that both sources have arrived.
    fn pump_sound(&mut self, now: u64) -> Result<()> {
        if self.sound && now > SECOND / 2 {
            let target = clock::sound_frame(now - SECOND / 2);
            if target >= self.shared.engine.lock().unwrap().mixer.position() + 4800 {
                return self.write_sound(target);
            }
        }
        Ok(())
    }

    fn write_sound(&mut self, target: u64) -> Result<()> {
        // In pieces of at most a second, so that a long wait never makes one huge sample.
        loop {
            let (samples, at) = {
                let mixer = &mut self.shared.engine.lock().unwrap().mixer;
                let at = mixer.position();
                (mixer.take(target, recoon_core::mixer::RATE as usize * 2), at)
            };
            if samples.is_empty() {
                return Ok(());
            }
            self.writer.sound(&samples, at)?;
        }
    }

    /// The length of the video and how many pictures this added, or nothing without a picture.
    fn finish(mut self, end: u64) -> Result<Option<(u64, u32)>> {
        let Some(last) = self.last else { return Ok(None) };
        let before = self.frames;
        let length = self.shared.engine.lock().unwrap().timeline.elapsed(end).max(last + self.step);
        // If the graphics card or the disk failed, the file is completed with what it has.
        let mut rest = || {
            self.empty()?;
            // The screen sends pictures only when it changes. Hold the last one to the end.
            if length > last + 2 * self.step && self.converter.has_picture() {
                self.converter.submit(length - self.step);
                self.empty()?;
                self.frames += 1;
            }
            if self.sound { self.write_sound(clock::sound_frame(length)) } else { Ok(()) }
        };
        let _ = rest();
        let added = self.frames - before;
        self.writer.finish()?;
        Ok(Some((length, added)))
    }

    /// Waits for every picture that is still on its way.
    fn empty(&mut self) -> Result<()> {
        while !self.converter.is_idle() {
            self.collect(true)?;
        }
        Ok(())
    }
}

/// Wakes the recorder's thread.
struct Event(isize);

impl Event {
    fn new() -> Result<Event> {
        Ok(Event(unsafe { CreateEventW(None, false, false, None)? }.0 as isize))
    }

    fn set(&self) {
        let _ = unsafe { SetEvent(HANDLE(self.0 as *mut _)) };
    }

    fn wait(&self, time: Duration) {
        unsafe { WaitForSingleObject(HANDLE(self.0 as *mut _), time.as_millis() as u32) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(HANDLE(self.0 as *mut _)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures a second that a screen of `hz` leaves in a video of `fps`.
    fn rate(hz: f64, fps: u32) -> f64 {
        let mut pace = Pace::new(fps);
        let mut count = 0;
        let seconds = 100.0;
        for i in 0..(hz * seconds) as u64 {
            let jitter = [0.0, 0.0015, -0.001, 0.002, -0.0005][i as usize % 5];
            let t = ((i as f64 / hz + jitter).max(0.0) * 1e9) as u64;
            if pace.is_due(t) {
                pace.wrote(t);
                count += 1;
            }
        }
        count as f64 / seconds
    }

    #[test]
    fn pace() {
        assert_eq!(rate(60.0, 60), 60.0);
        assert!(rate(60.1, 60) > 60.0);
        assert!(rate(59.94, 60) > 59.9);
        assert!((59.0..62.0).contains(&rate(144.0, 60)), "{}", rate(144.0, 60));
        assert!((29.0..31.0).contains(&rate(60.0, 30)), "{}", rate(60.0, 30));
        assert!((59.0..62.0).contains(&rate(240.0, 60)), "{}", rate(240.0, 60));
    }
}
