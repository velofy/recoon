//! What the user chose, kept in the registry under HKEY_CURRENT_USER\Software\Velofy\Recoon.
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, w};

const KEY: PCWSTR = w!(r"Software\Velofy\Recoon");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    pub fn letter(self) -> &'static str {
        match self {
            Size::Small => "S",
            Size::Medium => "M",
            Size::Large => "L",
        }
    }

    /// Width and height at 96 dots an inch.
    pub fn units(self) -> (f32, f32) {
        match self {
            Size::Small => (240.0, 135.0),
            Size::Medium => (336.0, 189.0),
            Size::Large => (480.0, 270.0),
        }
    }

    pub fn next(self) -> Size {
        match self {
            Size::Small => Size::Medium,
            Size::Medium => Size::Large,
            Size::Large => Size::Small,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub camera_on: bool,
    pub camera: String,
    pub size: Size,
    pub mirrored: bool,
    pub microphone_on: bool,
    pub microphone: String,
    pub computer_sound: bool,
    pub fps: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            camera_on: true,
            camera: String::new(),
            size: Size::Medium,
            mirrored: true,
            microphone_on: true,
            microphone: String::new(),
            computer_sound: true,
            fps: 60,
        }
    }
}

impl Settings {
    pub fn load() -> Settings {
        let d = Settings::default();
        let on = |name, default| number(name).map_or(default, |n| n != 0);
        Settings {
            camera_on: on(w!("cameraOn"), d.camera_on),
            camera: text(w!("cameraID")).unwrap_or(d.camera),
            size: text(w!("cameraSize")).and_then(|t| Size::ALL.into_iter().find(|s| s.letter() == t)).unwrap_or(d.size),
            mirrored: on(w!("mirrored"), d.mirrored),
            microphone_on: on(w!("microphoneOn"), d.microphone_on),
            microphone: text(w!("microphoneID")).unwrap_or(d.microphone),
            computer_sound: on(w!("systemAudio"), d.computer_sound),
            fps: if number(w!("fps")) == Some(30) { 30 } else { 60 },
        }
    }

    pub fn save(&self) {
        let number = |name, value: u32| unsafe {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some((&raw const value).cast()), 4);
        };
        let text = |name, value: &str| unsafe {
            let wide = HSTRING::from(value);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_SZ.0, Some(wide.as_ptr().cast()), wide.len() as u32 * 2 + 2);
        };
        number(w!("cameraOn"), self.camera_on as u32);
        text(w!("cameraID"), &self.camera);
        text(w!("cameraSize"), self.size.letter());
        number(w!("mirrored"), self.mirrored as u32);
        number(w!("microphoneOn"), self.microphone_on as u32);
        text(w!("microphoneID"), &self.microphone);
        number(w!("systemAudio"), self.computer_sound as u32);
        number(w!("fps"), self.fps);
    }
}

fn number(name: PCWSTR) -> Option<u32> {
    read_number(KEY, name)
}

/// A number from HKEY_CURRENT_USER.
pub fn read_number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) }
        .is_ok().then_some(value)
}

fn text(name: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) }
        .is_ok().then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
}
