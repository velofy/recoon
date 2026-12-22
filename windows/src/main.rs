//! Recoon for Windows: records the screen with your webcam in a small rectangle.
#![windows_subsystem = "windows"]
mod app;
mod camera;
mod clock;
mod draw;
mod gpu;
mod recorder;
mod selftest;
mod settings;
mod sound;
mod system;
mod view;
mod writer;

use std::sync::atomic::Ordering;

use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFStartup};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, w};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let test = match selftest::Test::from(&args) {
        Some(Ok(test)) => Some(test),
        Some(Err(usage)) => {
            println!("{usage}");
            std::process::exit(2);
        }
        None => None,
    };
    let testing = test.is_some();
    if !testing && app::is_running() {
        return;
    }
    let ran = if system::has_media() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).and_then(|()| app::run(test)).map_err(|e| e.message())
        }
    } else {
        Err("This edition of Windows comes without media features, which Recoon needs to write a video. \
             Add the Media Feature Pack in Settings, under Optional features.".into())
    };
    if let Err(why) = ran {
        if testing {
            println!("failed: {why}");
        } else {
            unsafe { MessageBoxW(None, &HSTRING::from(why), w!("Recoon"), MB_OK | MB_ICONERROR) };
        }
        std::process::exit(1);
    }
    std::process::exit(selftest::EXIT.load(Ordering::Relaxed));
}
