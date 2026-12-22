//! The webcam: reads its pictures, and shows them in a small rectangle that floats above
//! everything and can be dragged anywhere. The rectangle is a real window on the recorded
//! screen, so the video shows exactly what you see.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, E_ACCESSDENIED, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{HSTRING, PWSTR, Result};

use crate::clock;

/// A camera or a microphone.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub fn list() -> Vec<Device> {
    let find = || unsafe {
        let mut wanted = None;
        MFCreateAttributes(&mut wanted, 1)?;
        let wanted = wanted.unwrap();
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut found, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&wanted, &mut found, &mut count)?;
        let text = |device: &IMFActivate, key| {
            let (mut text, mut length) = (PWSTR::null(), 0);
            device.GetAllocatedString(key, &mut text, &mut length)?;
            let out = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0.cast()));
            Ok::<_, windows::core::Error>(out)
        };
        let mut out = Vec::new();
        for i in 0..count as usize {
            let Some(device) = std::ptr::read(found.add(i)) else { continue };
            if let (Ok(id), Ok(name)) = (text(&device, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK),
                                         text(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)) {
                out.push(Device { id, name });
            }
        }
        CoTaskMemFree(Some(found.cast()));
        Ok::<_, windows::core::Error>(out)
    };
    find().unwrap_or_default()
}

/// Where the rectangle's pictures come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Feed {
    Device(String),
    /// A drawn pattern that moves, for the self-test.
    Pattern,
    /// A video file, for the self-test.
    File(PathBuf),
}

/// What the camera has to tell the app.
pub enum News {
    /// A new picture is ready.
    Picture,
    /// Windows' privacy settings do not let Recoon use the camera.
    Blocked,
    /// The camera did not start, or stopped.
    Failed,
}

/// The size and direction that pictures should have.
#[derive(Default)]
struct Look {
    width: AtomicU32,
    height: AtomicU32,
    mirrored: AtomicBool,
}

/// A picture in the size of the rectangle, one u32 (0xAARRGGBB) for each pixel.
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Picture {
    /// The same picture in another size, quick and rough.
    pub fn scaled(&self, width: usize, height: usize) -> Picture {
        let pixels = (0..width * height)
            .map(|i| self.pixels[(i / width * self.height / height) * self.width + i % width * self.width / width]).collect();
        Picture { width, height, pixels }
    }
}

pub struct Camera {
    pub feed: Feed,
    look: Arc<Look>,
    newest: Arc<Mutex<Option<Picture>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Camera {
    /// Starts after `before` has let go of its camera.
    pub fn start(feed: Feed, before: Option<Camera>, tell: impl Fn(News) + Send + 'static) -> Camera {
        let look = Arc::new(Look::default());
        let newest = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let theirs = (feed.clone(), look.clone(), newest.clone(), stop.clone());
        let before = before.and_then(Camera::end);
        let thread = std::thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.join();
            }
            let (feed, look, newest, stop) = theirs;
            let show = |source: &Source| {
                let (w, h) = (look.width.load(Ordering::Relaxed) as usize, look.height.load(Ordering::Relaxed) as usize);
                if w > 0 && h > 0 {
                    let pixels = shrink(source, w, h, look.mirrored.load(Ordering::Relaxed));
                    *newest.lock().unwrap() = Some(Picture { width: w, height: h, pixels });
                    tell(News::Picture);
                }
            };
            let done = || stop.load(Ordering::Relaxed);
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if feed == Feed::Pattern {
                return pattern(show, done);
            }
            // A camera that another app holds, or that was pulled out, is tried again.
            let mut told = false;
            while !done() {
                let started = std::time::Instant::now();
                if let Err(e) = read(&feed, look.height.load(Ordering::Relaxed), &show, &done)
                    && !done()
                {
                    if !told || started.elapsed() > Duration::from_secs(5) {
                        told = true;
                        tell(if e.code() == E_ACCESSDENIED { News::Blocked } else { News::Failed });
                    }
                }
                for _ in 0..20 {
                    if !done() {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        });
        Camera { feed, look, newest, stop, thread: Some(thread) }
    }

    pub fn look(&self, width: u32, height: u32, mirrored: bool) {
        self.look.width.store(width, Ordering::Relaxed);
        self.look.height.store(height, Ordering::Relaxed);
        self.look.mirrored.store(mirrored, Ordering::Relaxed);
    }

    pub fn newest(&self) -> Option<Picture> {
        self.newest.lock().unwrap().clone()
    }

    /// Tells the camera to stop. The thread ends after its current picture.
    pub fn end(mut self) -> Option<JoinHandle<()>> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A picture as the camera sent it. Rows are `stride` bytes apart, from the bottom when negative.
struct Source<'a> {
    bytes: &'a [u8],
    width: usize,
    height: usize,
    stride: isize,
}

impl Source<'_> {
    fn row(&self, y: usize) -> &[u8] {
        let step = self.stride.unsigned_abs();
        let line = if self.stride < 0 { self.height - 1 - y } else { y };
        &self.bytes[line * step..][..self.width * 4]
    }
}

/// Fills `w` by `h` with the middle of the picture. Every source pixel counts, so that a large
/// camera picture does not shimmer in a small rectangle.
fn shrink(s: &Source, w: usize, h: usize, mirrored: bool) -> Vec<u32> {
    // The largest part of the source with the shape of the rectangle.
    let (part_w, part_h) = if s.width * h > s.height * w {
        ((s.height * w / h).max(1), s.height)
    } else {
        (s.width, (s.width * h / w).max(1))
    };
    let (left, top) = ((s.width - part_w) / 2, (s.height - part_h) / 2);
    // For each side: which source pixels belong to a target pixel. At least one.
    let spans = |from: usize, size: usize, count: usize| -> Vec<(usize, usize)> {
        (0..count).map(|i| {
            let a = i * size / count;
            let b = ((i + 1) * size / count).max(a + 1).min(size);
            (from + a.min(size - 1), from + b)
        }).collect()
    };
    let mut columns = spans(left, part_w, w);
    if mirrored {
        columns.reverse();
    }
    let mut out = vec![0u32; w * h];
    let mut sums = vec![[0u32; 3]; s.width];
    for (line, &(y0, y1)) in out.chunks_exact_mut(w).zip(&spans(top, part_h, h)) {
        sums[left..left + part_w].fill([0; 3]);
        for y in y0..y1 {
            let row = &s.row(y)[left * 4..(left + part_w) * 4];
            for (sum, px) in sums[left..left + part_w].iter_mut().zip(row.chunks_exact(4)) {
                sum[0] += px[0] as u32;
                sum[1] += px[1] as u32;
                sum[2] += px[2] as u32;
            }
        }
        for (px, &(x0, x1)) in line.iter_mut().zip(&columns) {
            let mut total = [0u32; 3];
            for sum in &sums[x0..x1] {
                for c in 0..3 {
                    total[c] += sum[c];
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let [b, g, r] = total.map(|t| (t + n / 2) / n);
            *px = 0xFF00_0000 | r << 16 | g << 8 | b;
        }
    }
    out
}

fn open(feed: &Feed, height: u32) -> Result<IMFSourceReader> {
    unsafe {
        let mut options = None;
        MFCreateAttributes(&mut options, 2)?;
        let options = options.unwrap();
        // Lets the reader decode MJPEG and convert colours.
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let reader = match feed {
            Feed::Device(id) => {
                let mut wanted = None;
                MFCreateAttributes(&mut wanted, 2)?;
                let wanted = wanted.unwrap();
                wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
                wanted.SetString(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &HSTRING::from(id))?;
                let source = MFCreateDeviceSource(&wanted)?;
                options.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 0)?;
                let reader = MFCreateSourceReaderFromMediaSource(&source, &options)?;
                if let Some(best) = best_type(&reader, height) {
                    reader.SetCurrentMediaType(VIDEO, None, &best)?;
                }
                reader
            }
            Feed::File(path) => MFCreateSourceReaderFromURL(&HSTRING::from(path.as_path()), &options)?,
            Feed::Pattern => return Err(windows::core::Error::empty()),
        };
        let size = reader.GetCurrentMediaType(VIDEO)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        wanted.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
        if reader.SetCurrentMediaType(VIDEO, None, &wanted).is_err() {
            wanted.DeleteItem(&MF_MT_FRAME_SIZE)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
        }
        Ok(reader)
    }
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// The smallest format that fills the largest rectangle, smooth before large. 720p is enough on
/// most screens and saves work.
fn best_type(reader: &IMFSourceReader, height: u32) -> Option<IMFMediaType> {
    let enough = (height as u64).max(720);
    let mut best: Option<((bool, bool, i64), IMFMediaType)> = None;
    for i in 0.. {
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(VIDEO, i) }) else { break };
        let (Ok(size), Ok(rate)) = (unsafe { (kind.GetUINT64(&MF_MT_FRAME_SIZE), kind.GetUINT64(&MF_MT_FRAME_RATE)) }) else { continue };
        let (h, fps) = (size & 0xFFFF_FFFF, (rate >> 32) as f64 / (rate & 0xFFFF_FFFF).max(1) as f64);
        let score = (fps >= 23.0, h >= enough, -(h as i64 - enough as i64).abs() * 100 - (fps - 30.0).abs() as i64);
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, kind));
        }
    }
    best.map(|(_, kind)| kind)
}

/// Shows pictures until `done`, or until the camera fails or the file ends.
fn read(feed: &Feed, height: u32, show: &impl Fn(&Source), done: &impl Fn() -> bool) -> Result<()> {
    let reader = open(feed, height)?;
    let start = clock::now();
    while !done() {
        let Some(time) = next(&reader, show)? else { return Ok(()) };
        if matches!(feed, Feed::File(_)) {
            let ahead = (start + time as u64 * 100).saturating_sub(clock::now());
            std::thread::sleep(Duration::from_nanos(ahead.min(clock::SECOND)));
        }
    }
    Ok(())
}

/// Reads one picture and returns its time, or nothing at the end.
fn next(reader: &IMFSourceReader, show: &impl Fn(&Source)) -> Result<Option<i64>> {
    loop {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        unsafe { reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(None);
        }
        let Some(sample) = sample else { continue };
        unsafe {
            let kind = reader.GetCurrentMediaType(VIDEO)?;
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize);
            let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(width as isize * 4, |s| s as i32 as isize);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = std::slice::from_raw_parts(data, length as usize);
            if width > 0 && height > 0 && stride.unsigned_abs() >= width * 4 && bytes.len() >= (height - 1) * stride.unsigned_abs() + width * 4 {
                show(&Source { bytes, width, height, stride });
            }
            buffer.Unlock()?;
        }
        return Ok(Some(time));
    }
}

/// The first picture of a video in `w` by `h`.
pub fn first_picture(path: &std::path::Path, w: usize, h: usize) -> Option<Picture> {
    let out = std::cell::RefCell::new(None);
    let reader = open(&Feed::File(path.into()), 0).ok()?;
    next(&reader, &|s| *out.borrow_mut() = Some(shrink(s, w, h, false))).ok()?;
    out.into_inner().map(|pixels| Picture { width: w, height: h, pixels })
}

/// Green on the left and violet on the right, so that a mirrored picture shows, with a white bar
/// that moves and a white box that flashes when the self-test beeps.
fn pattern(show: impl Fn(&Source), done: impl Fn() -> bool) {
    const W: usize = 640;
    const H: usize = 360;
    let mut bytes = vec![0u8; W * H * 4];
    while !done() {
        let now = clock::now();
        let bar = (now % clock::SECOND) as usize * W / clock::SECOND as usize;
        let flash = crate::sound::beeps_at(now);
        for (i, px) in bytes.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % W, i / W);
            let white = (bar..bar + 8).contains(&x) || flash && (240..400).contains(&x) && (120..240).contains(&y);
            let c: [u8; 3] = if white { [255; 3] } else if x < W / 2 { [60, 160, 20] } else { [200, 30, 150] };
            px[..3].copy_from_slice(&c);
        }
        show(&Source { bytes: &bytes, width: W, height: H, stride: W as isize * 4 });
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Space around the rectangle for its shadow, at 96 dots an inch.
pub const MARGIN: i32 = 14;
const RADIUS: f32 = 12.0;
const BORDER: f32 = 2.0;

/// The rectangle's round corners, white edge and shadow, worked out once for each size.
struct Frame {
    width: usize,
    height: usize,
    /// For each pixel: how much of the camera shows (0 to 256), and what to add to it.
    pixels: Vec<(u16, u32)>,
}

impl Frame {
    /// `width` and `height` are the camera's, `margin` goes around.
    fn new(width: usize, height: usize, margin: usize, scale: f32) -> Frame {
        let (full_w, full_h) = (width + 2 * margin, height + 2 * margin);
        let (cx, cy) = (full_w as f32 / 2.0, full_h as f32 / 2.0);
        let (hw, hh) = (width as f32 / 2.0, height as f32 / 2.0);
        // Distance to the edge of the rectangle, negative inside.
        let away = |x: f32, y: f32, inset: f32| {
            let r = RADIUS * scale - inset;
            let (dx, dy) = ((x - cx).abs() - (hw - inset - r), (y - cy).abs() - (hh - inset - r));
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
        };
        let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
        let mut pixels = Vec::with_capacity(full_w * full_h);
        for y in 0..full_h {
            for x in 0..full_w {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let body = cover(away(px, py, 0.0));
                let edge = body * (1.0 - cover(away(px, py, BORDER * scale))) * 0.9;
                let near = 1.0 - (away(px, py - 3.0 * scale, 0.0) / (margin as f32 - 3.0 * scale)).clamp(0.0, 1.0);
                let shadow = (1.0 - body) * near * near * 0.32;
                let white = (edge * 255.0).round() as u32;
                let alpha = ((body + shadow) * 255.0).round() as u32;
                pixels.push((((body - edge) * 256.0).round() as u16, alpha << 24 | white << 16 | white << 8 | white));
            }
        }
        Frame { width: full_w, height: full_h, pixels }
    }

    fn compose(&self, picture: &[u32], picture_width: usize, margin: usize, out: &mut [u32]) {
        for (i, (out, &(part, add))) in out.iter_mut().zip(&self.pixels).enumerate() {
            *out = match part {
                0 => add,
                part => {
                    let (x, y) = (i % self.width - margin, i / self.width - margin);
                    let c = picture[y * picture_width + x];
                    if part == 256 {
                        c | 0xFF00_0000
                    } else {
                        let channel = |shift: u32| ((c >> shift & 255) * part as u32 / 256) << shift;
                        add + channel(16) + channel(8) + channel(0)
                    }
                }
            };
        }
    }
}

/// Puts pictures on a layered window.
pub struct Glass {
    frame: Frame,
    margin: usize,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
}

impl Glass {
    pub fn new(width: u32, height: u32, scale: f32) -> Result<Glass> {
        let margin = (MARGIN as f32 * scale).round() as usize;
        let frame = Frame::new(width as usize, height as usize, margin, scale);
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: frame.width as i32,
                    biHeight: -(frame.height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Ok(Glass { frame, margin, dc, bitmap, old, bits: bits.cast() })
        }
    }

    /// Shows a picture, or a dark rectangle without one. `at` moves the window in the same step.
    pub fn show(&mut self, window: HWND, picture: Option<&Picture>, at: Option<(i32, i32)>) {
        let (w, h) = (self.frame.width - 2 * self.margin, self.frame.height - 2 * self.margin);
        let dark;
        let pixels = match picture {
            Some(p) if (p.width, p.height) == (w, h) => &p.pixels,
            _ => {
                dark = vec![0xFF15_161A; w * h];
                &dark
            }
        };
        unsafe {
            // Safety: the bitmap has exactly this many pixels and lives as long as `self`.
            let out = std::slice::from_raw_parts_mut(self.bits, self.frame.width * self.frame.height);
            self.frame.compose(pixels, w, self.margin, out);
            let size = SIZE { cx: self.frame.width as i32, cy: self.frame.height as i32 };
            let at = at.map(|(x, y)| POINT { x, y });
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let _ = UpdateLayeredWindow(window, None, at.as_ref().map(|p| p as *const _), Some(&size), Some(self.dc),
                                        Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8 by 4: the left half is 10, the right half is 200, the last row is 90.
    fn sample() -> Vec<u8> {
        (0..32).flat_map(|i| [if i / 8 == 3 { 90 } else if i % 8 < 4 { 10 } else { 200 }; 4]).collect()
    }

    fn blue(pixels: &[u32]) -> Vec<u32> {
        pixels.iter().map(|p| p & 255).collect()
    }

    #[test]
    fn shrinks_and_mirrors() {
        let bytes = sample();
        let s = Source { bytes: &bytes, width: 8, height: 4, stride: 32 };
        assert_eq!(blue(&shrink(&s, 4, 2, false)), [10, 10, 200, 200, 50, 50, 145, 145]);
        assert_eq!(blue(&shrink(&s, 4, 2, true)), [200, 200, 10, 10, 145, 145, 50, 50]);
        let upside_down = Source { stride: -32, ..s };
        assert_eq!(blue(&shrink(&upside_down, 4, 2, false)), [50, 50, 145, 145, 10, 10, 200, 200]);
    }

    #[test]
    fn crops_to_the_middle_and_enlarges() {
        let bytes = sample();
        let s = Source { bytes: &bytes, width: 8, height: 4, stride: 32 };
        assert_eq!(blue(&shrink(&s, 2, 4, false)), [10, 200, 10, 200, 10, 200, 90, 90]);
        assert_eq!(shrink(&s, 80, 45, false).len(), 80 * 45);
    }

    #[test]
    fn frame_is_open_in_the_middle_and_clear_outside() {
        let frame = Frame::new(336, 189, 14, 1.0);
        let at = |x: usize, y: usize| frame.pixels[y * frame.width + x];
        assert_eq!(at(frame.width / 2, frame.height / 2), (256, 0xFF00_0000));
        assert_eq!(at(0, 0).0, 0);
        assert!(at(0, 0).1 >> 24 < 3);
        // The white edge, in the middle of the left side.
        assert!(at(14, frame.height / 2).1 & 255 > 220);
        let mut out = vec![0; frame.pixels.len()];
        frame.compose(&vec![0xFF_123456; 336 * 189], 336, 14, &mut out);
        assert_eq!(out[frame.height / 2 * frame.width + frame.width / 2], 0xFF123456);
        // Colours never exceed the opacity, which Windows needs.
        assert!(out.iter().all(|p| (p >> 16 & 255).max(p >> 8 & 255).max(p & 255) <= p >> 24));
    }
}
