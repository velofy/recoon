//! Listens to the computer's sound and to a microphone.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use recoon_core::mixer::Mixer;
use recoon_core::timeline::Timeline;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::core::{HSTRING, Result};

use crate::clock::{self, SECOND};

const RATE: u32 = recoon_core::mixer::RATE as u32;

/// The engine: the video's clock and the mixer.
pub struct Engine {
    pub timeline: Timeline,
    pub mixer: Mixer,
    /// How many sound frames each source has sent, by its place in the mixer.
    pub heard: [u64; 2],
}

/// What to listen to. Each has its own place in the mixer.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Computer,
    /// A microphone by its ID.
    Microphone(String),
    /// A beep at the start of every second, for the self-test.
    Beep,
}

impl Source {
    fn place(&self) -> usize {
        if *self == Source::Computer { 0 } else { 1 }
    }
}

/// Feeds the mixer until `stop`. A device that is missing or goes away is tried again, so
/// recording goes on without it.
pub fn listen(source: Source, engine: Arc<Mutex<Engine>>, stop: Arc<AtomicBool>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut follow = Follow::default();
    let mut deliver = |samples: Vec<f32>, time: u64| {
        let mut engine = engine.lock().unwrap();
        let Some(t) = engine.timeline.map(time) else { return };
        let (samples, at) = follow.fit(samples, clock::sound_frame(t));
        engine.mixer.add(source.place(), &samples, at);
        engine.heard[source.place()] += samples.len() as u64 / 2;
    };
    if source == Source::Beep {
        return beep(&mut deliver, &stop);
    }
    while !stop.load(Ordering::Relaxed) {
        if let Ok(stream) = Stream::open(&source) {
            // An error means that the device went away, or that another one took its place.
            let _ = stream.run(&source, &mut deliver, &stop);
        }
        for _ in 0..20 {
            if !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    id: String,
}

impl Stream {
    fn open(source: &Source) -> Result<Stream> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, loopback) = match source {
                Source::Microphone(id) => {
                    let chosen = devices.GetDevice(&HSTRING::from(id));
                    let usable = chosen.and_then(|d| if d.GetState()? == DEVICE_STATE_ACTIVE { Ok(d) } else { Err(windows::core::Error::empty()) });
                    (usable.or_else(|_| devices.GetDefaultAudioEndpoint(eCapture, eConsole))?, 0)
                }
                _ => (devices.GetDefaultAudioEndpoint(eRender, eConsole)?, AUDCLNT_STREAMFLAGS_LOOPBACK),
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            // Windows converts whatever the device has to 48 kHz stereo.
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = loopback | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000, 0, &format, None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Stream { client, capture, id: device_id(&device)? })
        }
    }

    fn run(&self, source: &Source, deliver: &mut impl FnMut(Vec<f32>, u64), stop: &AtomicBool) -> Result<()> {
        let mut checked = Instant::now();
        loop {
            let last = stop.load(Ordering::Relaxed);
            self.drain(deliver)?;
            if last {
                return Ok(());
            }
            if *source == Source::Computer && checked.elapsed() > Duration::from_millis(500) {
                checked = Instant::now();
                if default_speaker().is_some_and(|id| id != self.id) {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn drain(&self, deliver: &mut impl FnMut(Vec<f32>, u64)) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags, mut time) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))?;
                let count = frames as usize * 2;
                let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    vec![0.0; count]
                } else {
                    std::slice::from_raw_parts(data as *const f32, count).to_vec()
                };
                self.capture.ReleaseBuffer(frames)?;
                // The device's own time of the first sample, in units of 100 ns.
                let broken = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || time == 0;
                let length = frames as u64 * SECOND / RATE as u64;
                deliver(samples, if broken { clock::now().saturating_sub(length) } else { time * 100 });
            }
            Ok(())
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

pub fn device_id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let id = device.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0.cast()));
        Ok(text)
    }
}

fn default_speaker() -> Option<String> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        device_id(&devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?).ok()
    }
}

/// True for the first tenth of every second. The self-test's camera flashes at the same time.
pub fn beeps_at(time: u64) -> bool {
    time % SECOND < SECOND / 10
}

fn beep(deliver: &mut impl FnMut(Vec<f32>, u64), stop: &AtomicBool) {
    const PIECE: u64 = RATE as u64 / 100;
    let start = clock::now();
    let mut done = 0u64;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        while start + (done + PIECE) * SECOND / RATE as u64 <= clock::now() {
            let time = |frame: u64| start + frame * SECOND / RATE as u64;
            let samples = (done..done + PIECE).flat_map(|f| {
                let x = if beeps_at(time(f)) { (f as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5 } else { 0.0 };
                [x, x]
            }).collect();
            deliver(samples, time(done));
            done += PIECE;
        }
    }
}

/// Keeps one source end to end. A sound card's clock is never exactly the computer's, so over
/// minutes its samples run ahead or fall behind. One frame more or less now and then follows it,
/// which nobody hears. A jump of 10 ms would click.
#[derive(Default)]
struct Follow {
    next: Option<u64>,
    lag: f32,
}

impl Follow {
    /// Ten milliseconds: further off than this is a real gap.
    const GAP: i64 = 480;

    fn fit(&mut self, samples: Vec<f32>, at: u64) -> (Vec<f32>, u64) {
        let count = samples.len() as u64 / 2;
        let error = self.next.map(|next| at as i64 - next as i64);
        match (self.next, error) {
            (Some(next), Some(error)) if error.abs() <= Self::GAP => {
                self.lag += (error as f32 - self.lag) * 0.02;
                let target = if count < 100 {
                    count
                } else if self.lag > 24.0 {
                    count + 1
                } else if self.lag < -24.0 {
                    count - 1
                } else {
                    count
                };
                self.next = Some(next + target);
                (stretch(samples, target as usize), next)
            }
            _ => {
                self.lag = 0.0;
                self.next = Some(at + count);
                (samples, at)
            }
        }
    }
}

/// The same sound in `target` frames.
fn stretch(samples: Vec<f32>, target: usize) -> Vec<f32> {
    let count = samples.len() / 2;
    if count == target || count < 2 || target < 2 {
        return samples;
    }
    let step = (count - 1) as f64 / (target - 1) as f64;
    let mut out = Vec::with_capacity(target * 2);
    for i in 0..target {
        let place = i as f64 * step;
        let a = (place as usize).min(count - 2);
        let part = (place - a as f64) as f32;
        for channel in 0..2 {
            let (x, y) = (samples[a * 2 + channel], samples[(a + 1) * 2 + channel]);
            out.push(x + (y - x) * part);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_sound_card_never_opens_a_gap() {
        // 200 parts in a million fast: 600 frames in a minute, far more than a real card.
        let mut follow = Follow::default();
        let (mut end, mut most) = (None, 0i64);
        for i in 0..60_000u64 {
            let truth = i * 480 - i * 480 / 5000;
            let (samples, at) = follow.fit(vec![0.25; 960], truth);
            if let Some(end) = end {
                assert_eq!(at, end, "piece {i}");
            }
            assert!(samples.iter().all(|x| (x - 0.25).abs() < 1e-6));
            most = most.max((at as i64 - truth as i64).abs());
            end = Some(at + samples.len() as u64 / 2);
        }
        assert!(most < 60, "{most} frames off");
    }

    #[test]
    fn silence_is_a_gap() {
        let mut follow = Follow::default();
        assert_eq!(follow.fit(vec![0.0; 960], 1000).1, 1000);
        assert_eq!(follow.fit(vec![0.0; 960], 1490).1, 1480);
        assert_eq!(follow.fit(vec![0.0; 960], 90_000).1, 90_000);
    }

    #[test]
    fn stretching_keeps_the_ends() {
        let ramp: Vec<f32> = (0..480).flat_map(|i| [i as f32, -(i as f32)]).collect();
        let longer = stretch(ramp, 481);
        assert_eq!(longer.len(), 962);
        assert_eq!((longer[0], longer[960], longer[961]), (0.0, 479.0, -479.0));
    }
}
