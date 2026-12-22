#![windows_subsystem = "windows"]
mod camera;
mod clock;
mod draw;
mod gpu;
mod recorder;
mod sound;
mod writer;

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let run = || -> Result<recorder::Recording, String> {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0).map_err(|e| e.message())?;
        }
        let monitor = unsafe { windows::Win32::Graphics::Gdi::MonitorFromPoint(Default::default(), windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY) };
        let screen = recorder::Screen(monitor.0 as isize);
        let (w, h) = screen.pixels().map_err(|e| format!("pixels: {e}"))?;
        let encoding = writer::choose(&recoon_core::picture::plan(w, h, 60), 60)?;
        println!("{encoding:?}");
        let r = recorder::Recorder::start(recorder::Options {
            screen, output: args[3].clone().into(), fps: 60, encoding, sources: vec![sound::Source::Computer, sound::Source::Beep],
        }, || println!("interrupted"))?;
        std::thread::sleep(Duration::from_secs_f64(args[2].parse().unwrap()));
        r.stop()
    };
    match run() {
        Ok(r) => println!("ok {r:?}"),
        Err(e) => {
            println!("failed: {e}");
            std::process::exit(1);
        }
    }
}
