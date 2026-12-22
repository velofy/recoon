//! The computer's clock in nanoseconds. Pictures and sound carry times from the same clock.
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const SECOND: u64 = 1_000_000_000;

pub fn now() -> u64 {
    let (mut count, mut rate) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut rate);
    }
    (count as u128 * SECOND as u128 / rate.max(1) as u128) as u64
}

/// The sound frame that belongs to a moment in the video.
pub fn sound_frame(t: u64) -> u64 {
    ((t as u128 * recoon_core::mixer::RATE as u128 + SECOND as u128 / 2) / SECOND as u128) as u64
}

/// "01:23", or "1:02:03" from an hour.
pub fn text(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn text() {
        assert_eq!(super::text(0.9), "00:00");
        assert_eq!(super::text(83.0), "01:23");
        assert_eq!(super::text(3723.0), "1:02:03");
    }

    #[test]
    fn frames() {
        assert_eq!(super::sound_frame(super::SECOND), 48_000);
        assert_eq!(super::sound_frame(10_000_000), 480);
    }
}
