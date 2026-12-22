//! Records without a click and reports what came out, so that a build machine can check the app.
//! It goes through the same steps as a person: countdown, recording, pause, stop.
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::app::{self, App, Kind, Phase};
use crate::camera::Feed;
use crate::clock::{self, SECOND};
use crate::recorder::Recording;
use crate::settings::Size;
use crate::writer::Encoding;

pub static EXIT: AtomicI32 = AtomicI32::new(0);

#[derive(Default)]
pub struct Test {
    pub seconds: f64,
    pub output: PathBuf,
    pub pause: bool,
    pub feed: Option<Feed>,
    pub beep: bool,
    /// Record without the computer's sound, or without the microphone.
    pub no_computer_sound: bool,
    pub no_microphone: bool,
    /// Leaves the app's own windows in the video, to prove that they were there to be left out.
    pub show_all: bool,
    pub dark: Option<bool>,
    /// Draw the windows into this folder instead of recording.
    pub pictures: Option<PathBuf>,
    stage: Stage,
}

#[derive(Default)]
enum Stage {
    #[default]
    Ready,
    Starting,
    Recording(u64),
    Paused(u64),
    /// Started at the first, paused for the second.
    Resumed(u64, u64),
    Stopping,
}

impl Test {
    /// Reads the command line. Nothing when Recoon was started as usual.
    pub fn from(args: &[String]) -> Option<std::result::Result<Test, String>> {
        let after = |name: &str, n: usize| args.iter().position(|a| a == name).and_then(|i| args.get(i + n));
        let has = |name: &str| args.iter().any(|a| a == name);
        if let Some(folder) = after("--pictures", 1) {
            return Some(Ok(Test { pictures: Some(folder.into()), seconds: 83.0, feed: Some(Feed::Pattern), ..Default::default() }));
        }
        if !has("--selftest") {
            return None;
        }
        let (Some(seconds), Some(output)) = (after("--selftest", 1).and_then(|s| s.parse::<f64>().ok()), after("--selftest", 2)) else {
            return Some(Err("usage: Recoon.exe --selftest <seconds> <out.mp4> [--pause] [--test-camera] [--camera-file <video>] \
                             [--beep] [--no-computer-sound] [--no-microphone] [--show-all]".into()));
        };
        let feed = after("--camera-file", 1).map(|f| Feed::File(f.into())).or(has("--test-camera").then_some(Feed::Pattern));
        // Recoon works in its own folder, so a short name has to become a full one here.
        let output = std::path::absolute(output).unwrap_or_else(|_| output.into());
        Some(Ok(Test {
            seconds, output, feed, pause: has("--pause"), beep: has("--beep"), show_all: has("--show-all"),
            no_computer_sound: has("--no-computer-sound"), no_microphone: has("--no-microphone"), ..Default::default()
        }))
    }

    pub fn failed(&self, why: &str) {
        say(&format!("failed: {why}"));
        EXIT.store(1, Ordering::Relaxed);
    }
}

fn say(text: &str) {
    println!("{text}");
    let _ = std::io::stdout().flush();
}

/// The next step, several times a second.
pub fn step(app: &mut App) {
    let now = clock::now();
    let phase = app.phase();
    let Some(test) = &mut app.test else { return };
    if let Some(folder) = test.pictures.clone() {
        app.stop_timer(app::TEST);
        draw(app, &folder);
        return app.quit();
    }
    let length = (test.seconds * SECOND as f64) as u64;
    let next = match test.stage {
        Stage::Ready => Stage::Starting,
        Stage::Starting if phase == Phase::Recording => Stage::Recording(now),
        Stage::Recording(at) if test.pause && now >= at + length / 2 => Stage::Paused(at),
        Stage::Recording(at) if !test.pause && now >= at + length => Stage::Stopping,
        Stage::Paused(at) if now >= at + length / 2 + 2 * SECOND => Stage::Resumed(at, now - at - length / 2),
        Stage::Resumed(at, paused) if now >= at + length + paused => Stage::Stopping,
        _ => return,
    };
    let act: fn(&mut App) = match next {
        Stage::Starting => |app| {
            app.step_aside();
            app.toggle();
            app.timer(app::TEST, 15);
        },
        Stage::Paused(_) | Stage::Resumed(..) => App::toggle_pause,
        Stage::Stopping => |app| {
            app.stop_timer(app::TEST);
            for kind in [Kind::Main, Kind::Bar, Kind::Camera] {
                let (visible, r) = app.whereabouts(kind);
                say(&format!("window {kind:?} visible={visible} x={} y={} w={} h={}", r.left, r.top, r.right - r.left, r.bottom - r.top));
            }
            app.stop(false);
        },
        _ => |_| {},
    };
    test.stage = next;
    act(app);
}

pub fn finished(app: &mut App, recording: &std::result::Result<Recording, String>) {
    match recording {
        Ok(r) => say(&format!("ok {}x{} {:.2}s frames={} dropped={} encoder=\"{}\" device=\"{}\" computer={} microphone={}",
                              r.width, r.height, r.seconds, r.frames, r.dropped, r.encoding.name(), r.adapter, r.heard[0], r.heard[1])),
        Err(why) => {
            say(&format!("failed: {why}"));
            EXIT.store(1, Ordering::Relaxed);
        }
    }
    app.quit();
}

/// Pictures of each window at 100% and 200%, in light and dark mode.
fn draw(app: &mut App, folder: &std::path::Path) {
    let _ = std::fs::create_dir_all(folder);
    let encoding = Encoding { width: 3840, height: 2160, hevc: false, hardware: true, bits_per_second: 0 };
    let recording = Recording {
        path: PathBuf::new(), seconds: 83.0, width: 3840, height: 2160, frames: 0, dropped: 0, encoding, adapter: String::new(), heard: [0; 2],
    };
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        app.set_dark(dark);
        for (trouble, name) in [(false, "main"), (true, "trouble")] {
            app::sample(app, recording.clone(), Size::Medium, trouble);
            for scale in [1, 2] {
                app.load_logo(scale as f32);
                save(app, Kind::Main, scale, folder.join(format!("{name}-{mode}-{scale}x.bmp")));
            }
        }
        for (kind, name) in [(Kind::Bar, "bar"), (Kind::Countdown, "countdown"), (Kind::Finished, "finished")] {
            save(app, kind, 2, folder.join(format!("{name}-{mode}-2x.bmp")));
        }
    }
    say("ok pictures");
}

fn save(app: &App, kind: Kind, scale: u32, path: PathBuf) {
    let Some((mut pixels, w, h)) = app.picture(kind, scale as f32) else {
        say(&format!("failed: {} could not be drawn", path.display()));
        return EXIT.store(1, Ordering::Relaxed);
    };
    // What is see-through gets a grey behind it.
    for px in pixels.chunks_exact_mut(4) {
        let through = 255 - px[3] as u32;
        for c in &mut px[..3] {
            *c = (*c as u32 + 140 * through / 255).min(255) as u8;
        }
        px[3] = 255;
    }
    let mut file = b"BM".to_vec();
    for n in [54 + pixels.len() as u32, 0, 54, 40, w, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, pixels.len() as u32, 2835, 2835, 0, 0] {
        file.extend_from_slice(&n.to_le_bytes());
    }
    file.extend_from_slice(&pixels);
    if std::fs::write(&path, file).is_err() {
        EXIT.store(1, Ordering::Relaxed);
    }
}
