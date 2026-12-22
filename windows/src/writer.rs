//! Writes the video file: H.264 or HEVC, and one AAC track.
use std::path::Path;

use recoon_core::picture::Plan;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, HSTRING, Interface, Result};

use crate::clock::SECOND;

/// Puts the index at the front of the file, so that a web player can start at once.
const MF_MPEG4SINK_MOOV_BEFORE_MDAT: GUID = GUID::from_u128(0xf672e3ac_e1e6_4f10_b5ec_5f3b30828816);
const AUDIO_RATE: u32 = recoon_core::mixer::RATE as u32;

/// How the video is encoded on this computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Encoding {
    pub width: u32,
    pub height: u32,
    pub hevc: bool,
    pub hardware: bool,
    pub bits_per_second: u32,
}

impl Encoding {
    pub fn name(&self) -> &'static str {
        match (self.hevc, self.hardware) {
            (true, true) => "HEVC, graphics card",
            (true, false) => "HEVC, processor",
            (false, true) => "H.264, graphics card",
            (false, false) => "H.264, processor",
        }
    }
}

/// The largest H.264 picture that encoders take. A larger screen without HEVC is made smaller.
fn fit_h264(plan: &Plan) -> (u32, u32) {
    let scale = (4096.0 / plan.width as f64).min(2304.0 / plan.height as f64).min(1.0);
    let even = |side: u32| ((side as f64 * scale) as u32 / 2 * 2).max(2);
    (even(plan.width), even(plan.height))
}

/// The best encoding that works here, in this order. Each one is tried on a few pictures,
/// because some graphics drivers offer an encoder that then fails.
pub fn choose(plan: &Plan, fps: u32) -> std::result::Result<Encoding, String> {
    let bits = |b: u64| b.min(u32::MAX as u64) as u32;
    let (width, height) = fit_h264(plan);
    let small = recoon_core::picture::plan(width, height, fps);
    let h264 = Encoding { width, height, hevc: false, hardware: true, bits_per_second: bits(small.bits_per_second) };
    let mut choices = vec![h264, Encoding { hardware: false, ..h264 }];
    if plan.hevc {
        choices.insert(0, Encoding {
            width: plan.width, height: plan.height, hevc: true, hardware: true, bits_per_second: bits(plan.bits_per_second),
        });
    }
    let mut why = String::new();
    for choice in choices {
        match try_out(choice, fps) {
            Ok(true) => return Ok(choice),
            Ok(false) => {}
            Err(e) => why = e.message(),
        }
    }
    Err(format!("This PC has no video encoder that works. {why}").trim_end().to_string())
}

fn try_out(encoding: Encoding, fps: u32) -> Result<bool> {
    let writer = Writer::open(None, encoding, fps, false)?;
    if encoding.hardware && !writer.on_graphics_card() {
        return Ok(false);
    }
    for i in 0..4 {
        writer.picture(i * SECOND / fps as u64, |nv12| nv12.fill(128))?;
    }
    writer.finish().map(|()| true)
}

pub struct Writer {
    sink: IMFSinkWriter,
    encoding: Encoding,
    video: u32,
    audio: Option<u32>,
    frame: u64,
}

impl Writer {
    /// Writes to the file at `path`, or to a passing one.
    pub fn open(path: Option<&Path>, encoding: Encoding, fps: u32, sound: bool) -> Result<Writer> {
        unsafe {
            let options = attributes(6)?;
            options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, encoding.hardware as u32)?;
            // Never make the capture wait for the encoder. The recorder watches the queue itself.
            options.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            options.SetUINT32(&MF_MPEG4SINK_MOOV_BEFORE_MDAT, 1)?;
            // Readable as well, because moving the index to the front reads the file again.
            let file = match path {
                Some(path) => MFCreateFile(MF_ACCESSMODE_READWRITE, MF_OPENMODE_DELETE_IF_EXIST, MF_FILEFLAGS_NONE, &HSTRING::from(path))?,
                // Windows deletes this one when it is closed.
                None => MFCreateTempFile(MF_ACCESSMODE_READWRITE, MF_OPENMODE_DELETE_IF_EXIST, MF_FILEFLAGS_NONE)?,
            };
            let sink = MFCreateSinkWriterFromURL(None, &file, &options)?;

            let output = video_type(&encoding, fps, if encoding.hevc { MFVideoFormat_HEVC } else { MFVideoFormat_H264 })?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, encoding.bits_per_second)?;
            if !encoding.hevc {
                output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            }
            let video = sink.AddStream(&output)?;

            let input = video_type(&encoding, fps, MFVideoFormat_NV12)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, encoding.width)?;
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            let how = attributes(6)?;
            how.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32)?;
            how.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, encoding.bits_per_second)?;
            how.SetUINT32(&CODECAPI_AVEncMPVGOPSize, fps * 2)?;
            how.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
            how.SetUINT32(&CODECAPI_AVEncCommonRealTime, 1)?;
            // An encoder that refuses these settings still works with its own.
            sink.SetInputMediaType(video, &input, &how).or_else(|_| sink.SetInputMediaType(video, &input, None))?;

            let audio = if sound { Some(add_sound(&sink)?) } else { None };
            sink.BeginWriting()?;
            Ok(Writer { sink, encoding, video, audio, frame: SECOND / fps as u64 })
        }
    }

    pub fn on_graphics_card(&self) -> bool {
        let find = || unsafe {
            let sink = self.sink.cast::<IMFSinkWriterEx>()?;
            for i in 0.. {
                let (mut kind, mut transform) = (GUID::zeroed(), None);
                sink.GetTransformForStream(self.video, i, Some(&mut kind), &mut transform)?;
                if let (MFT_CATEGORY_VIDEO_ENCODER, Some(t)) = (kind, transform) {
                    return Ok(t.GetAttributes().is_ok_and(|a| a.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute).is_ok()));
                }
            }
            Ok::<_, windows::core::Error>(false)
        };
        find().unwrap_or(false)
    }

    /// Adds one picture at `time`. `fill` writes it as NV12.
    pub fn picture(&self, time: u64, fill: impl FnOnce(&mut [u8])) -> Result<()> {
        let size = self.encoding.width * self.encoding.height * 3 / 2;
        self.write(self.video, time, self.frame, size, fill)
    }

    /// Adds sound (left, right, left, ..) that starts at sound frame `at`.
    pub fn sound(&self, samples: &[f32], at: u64) -> Result<()> {
        let Some(stream) = self.audio else { return Ok(()) };
        let time = |frame: u64| frame * SECOND / AUDIO_RATE as u64;
        let end = at + samples.len() as u64 / 2;
        self.write(stream, time(at), time(end) - time(at), samples.len() as u32 * 2, |bytes| {
            for (out, x) in bytes.chunks_exact_mut(2).zip(samples) {
                out.copy_from_slice(&((x * 32767.0).round() as i16).to_le_bytes());
            }
        })
    }

    fn write(&self, stream: u32, time: u64, length: u64, size: u32, fill: impl FnOnce(&mut [u8])) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(size)?;
            let mut bytes = std::ptr::null_mut();
            buffer.Lock(&mut bytes, None, None)?;
            fill(std::slice::from_raw_parts_mut(bytes, size as usize));
            buffer.Unlock()?;
            buffer.SetCurrentLength(size)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime((time / 100) as i64)?;
            sample.SetSampleDuration((length / 100) as i64)?;
            self.sink.WriteSample(stream, &sample)
        }
    }

    /// Pictures that wait for the encoder.
    pub fn waiting(&self) -> u64 {
        let mut s = MF_SINK_WRITER_STATISTICS { cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32, ..Default::default() };
        match unsafe { self.sink.GetStatistics(self.video, &mut s) } {
            Ok(()) => s.qwNumSamplesReceived.saturating_sub(s.qwNumSamplesEncoded),
            Err(_) => 0,
        }
    }

    /// Encodes what is left and completes the file.
    pub fn finish(self) -> Result<()> {
        unsafe { self.sink.Finalize() }
    }
}

fn attributes(count: u32) -> Result<IMFAttributes> {
    let mut a = None;
    unsafe { MFCreateAttributes(&mut a, count)? };
    Ok(a.unwrap())
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

fn video_type(encoding: &Encoding, fps: u32, format: GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &format)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(encoding.width, encoding.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

fn add_sound(sink: &IMFSinkWriter) -> Result<u32> {
    unsafe {
        let basics = |format: GUID, bytes_per_second: u32| {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, &format)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)?;
            Ok::<_, windows::core::Error>(t)
        };
        let stream = sink.AddStream(&basics(MFAudioFormat_AAC, 192_000 / 8)?)?;
        let input = basics(MFAudioFormat_PCM, AUDIO_RATE * 4)?;
        input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        sink.SetInputMediaType(stream, &input, None)?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_screens_fit_h264() {
        let fit = |w, h| super::fit_h264(&recoon_core::picture::plan(w, h, 60));
        assert_eq!(fit(1920, 1080), (1920, 1080));
        assert_eq!(fit(5120, 2880), (4096, 2304));
        assert_eq!(fit(7680, 2160), (4096, 1152));
        assert_eq!(fit(2160, 3840), (1296, 2304));
    }
}
