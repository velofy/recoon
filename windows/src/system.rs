//! Small jobs that Windows does for the app: lists of screens and microphones, files, the
//! clipboard, menus and colours.
use std::path::{Path, PathBuf};

use windows::Devices::Enumeration::{DeviceAccessInformation, DeviceAccessStatus, DeviceClass};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Devices::Display::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Controls::LoadIconWithScaleDown;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCSTR, PCWSTR, Result, w};

use crate::camera::Device;
use crate::recorder::Screen;

/// The number of the icon inside the program.
pub const ICON: usize = 1;

/// A connected display.
#[derive(Clone, Debug)]
pub struct Display {
    pub screen: Screen,
    pub name: String,
    pub main: bool,
    /// The part without the taskbar.
    pub work: RECT,
    pub scale: f32,
}

pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // Safety: `displays` passes its own list and waits for this to end.
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut monitors as isize)) };
    let names = display_names();
    let mut out: Vec<Display> = Vec::new();
    for (i, monitor) in monitors.into_iter().enumerate() {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut dpi, mut same) = (96, 96);
        unsafe {
            if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                continue;
            }
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        }
        let name = names.iter().find(|(source, name)| *source == info.szDevice && !name.is_empty())
            .map_or_else(|| format!("Display {}", i + 1), |(_, name)| name.clone());
        let twins = out.iter().filter(|d| d.name == name).count();
        out.push(Display {
            screen: Screen(monitor.0 as isize),
            name: if twins > 0 { format!("{name} ({})", twins + 1) } else { name },
            main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            work: info.monitorInfo.rcWork,
            scale: dpi as f32 / 96.0,
        });
    }
    out.sort_by_key(|d| !d.main);
    out
}

/// The names that the makers gave to the displays, such as "DELL U2720Q".
fn display_names() -> Vec<([u16; 32], String)> {
    let (mut path_count, mut mode_count) = (0, 0);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count).is_err() {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None).is_err() {
            return Vec::new();
        }
        paths.iter().take(path_count as usize).filter_map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&source) as u32,
                adapterId: path.sourceInfo.adapterId, id: path.sourceInfo.id,
            };
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&target) as u32,
                adapterId: path.targetInfo.adapterId, id: path.targetInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
                return None;
            }
            Some((source.viewGdiDeviceName, from_wide(&target.monitorFriendlyDeviceName)))
        }).collect()
    }
}

fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

pub fn microphones() -> Vec<Device> {
    let find = || unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut out = Vec::new();
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            out.push(Device { id: crate::sound::device_id(&device)?, name });
        }
        // The one that Windows prefers comes first, so that it is used until the user picks another.
        if let Ok(first) = devices.GetDefaultAudioEndpoint(eCapture, windows::Win32::Media::Audio::eConsole) {
            let id = crate::sound::device_id(&first)?;
            out.sort_by_key(|d| d.id != id);
        }
        Ok::<_, windows::core::Error>(out)
    };
    find().unwrap_or_default()
}

/// Whether Windows' privacy settings keep the camera and the microphone from Recoon.
pub fn blocked() -> (bool, bool) {
    let denied = |class| {
        let status = DeviceAccessInformation::CreateFromDeviceClass(class).and_then(|a| a.CurrentStatus());
        matches!(status, Ok(DeviceAccessStatus::DeniedByUser | DeviceAccessStatus::DeniedBySystem))
    };
    (denied(DeviceClass::VideoCapture), denied(DeviceClass::AudioCapture))
}

/// Dark mode, and the user's colour for it as 0xRRGGBB.
pub fn look(force_dark: Option<bool>) -> (bool, u32) {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let dark = force_dark.unwrap_or_else(|| crate::settings::read_number(key, w!("AppsUseLightTheme")) == Some(0));
    let kind = if dark { UIColorType::AccentLight2 } else { UIColorType::AccentDark1 };
    let accent = UISettings::new().and_then(|s| s.GetColorValue(kind))
        .map_or(if dark { 0x60CDFF } else { 0x005FB8 }, |c| (c.R as u32) << 16 | (c.G as u32) << 8 | c.B as u32);
    (dark, accent)
}

/// Lets the menus follow dark mode. Windows has this only under a number (since version 1903).
pub fn dark_menus() {
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        if let Some(set) = GetProcAddress(library, PCSTR(135 as *const u8)) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(1);
        }
        if let Some(flush) = GetProcAddress(library, PCSTR(136 as *const u8)) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

/// The app's icon as pixels (blue, green, red, alpha), ready to draw.
pub fn logo(side: u32) -> Option<(Vec<u8>, u32)> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let icon = LoadIconWithScaleDown(Some(module.into()), PCWSTR(ICON as *const u16), side as i32, side as i32).ok()?;
        let mut parts = ICONINFO::default();
        let read = GetIconInfo(icon, &mut parts);
        let _ = DestroyIcon(icon);
        read.ok()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side as i32, biHeight: -(side as i32),
                biPlanes: 1, biBitCount: 32, ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (side * side * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, parts.hbmColor, 0, side, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
        for px in pixels.chunks_exact_mut(4) {
            for c in 0..3 {
                px[c] = (px[c] as u32 * px[3] as u32 / 255) as u8;
            }
        }
        (lines == side as i32).then_some((pixels, side))
    }
}

/// The user's Videos folder.
pub fn videos() -> PathBuf {
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_CREATE, None) {
            Ok(path) => {
                let out = PathBuf::from(path.to_string().unwrap_or_default());
                CoTaskMemFree(Some(path.0.cast()));
                out
            }
            Err(_) => std::env::home_dir().unwrap_or_default().join("Videos"),
        }
    }
}

/// Bytes that are free where `folder` is.
pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok().map(|()| free)
}

/// Opens a file, a folder or a page of the Settings app.
pub fn open(what: &HSTRING) {
    unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
}

pub fn show_in_folder(path: &Path) {
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(path));
        if !item.is_null() {
            let _ = SHOpenFolderAndSelectItems(item, None, 0);
            ILFree(Some(item));
        }
    }
}

/// Moves a file to the Recycle Bin. Where there is none, Windows asks first.
pub fn recycle(path: &Path) -> bool {
    let from: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut job = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut job) == 0 && !job.fAnyOperationsAborted.as_bool() }
}

/// Puts the file itself on the clipboard, for pasting into a chat, a mail or a folder.
pub fn copy_file(window: HWND, path: &Path) -> Result<()> {
    let names: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let head = size_of::<DROPFILES>();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, head + names.len() * 2)?;
        let start = GlobalLock(memory).cast::<u8>();
        start.cast::<DROPFILES>().write_unaligned(DROPFILES { pFiles: head as u32, fWide: true.into(), ..Default::default() });
        std::ptr::copy_nonoverlapping(names.as_ptr().cast(), start.add(head), names.len() * 2);
        let _ = GlobalUnlock(memory);
        OpenClipboard(Some(window))?;
        let put = EmptyClipboard().and_then(|()| SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(memory.0))));
        let _ = CloseClipboard();
        put.map(|_| ())
    }
}

/// True when this edition of Windows can play and write video. The N editions come without.
pub fn has_media() -> bool {
    unsafe {
        [w!("mfplat.dll"), w!("mfreadwrite.dll")].into_iter()
            .all(|name| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok())
    }
}

/// One line of a menu.
pub struct Item<T> {
    pub text: String,
    pub ticked: bool,
    /// Nothing makes this line a separator.
    pub choice: Option<T>,
}

/// Opens a menu and waits for a choice. `right` puts its right side at `x`.
pub fn menu<T: Clone>(window: HWND, items: &[Item<T>], x: i32, y: i32, right: bool) -> Option<T> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (i, item) in items.iter().enumerate() {
            let flags = if item.choice.is_none() { MF_SEPARATOR } else if item.ticked { MF_STRING | MF_CHECKED } else { MF_STRING };
            // Windows reads & as a mark for the next letter.
            let _ = AppendMenuW(menu, flags, i + 1, &HSTRING::from(item.text.replace('&', "&&")));
        }
        let _ = SetForegroundWindow(window);
        let side = if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let picked = TrackPopupMenuEx(menu, (side | TPM_RETURNCMD | TPM_NONOTIFY).0, x, y, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        items.get((picked.0 as usize).checked_sub(1)?)?.choice.clone()
    }
}
