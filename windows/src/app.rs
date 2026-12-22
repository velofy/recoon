//! The app: its windows, and what happens when something is pressed.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::{
    SetWindowThemeAttribute, WM_MOUSELEAVE, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::camera::{self, Camera, Device, Feed, Glass, News, Picture};
use crate::clock;
use crate::draw::{Graphics, Rect, Surface};
use crate::recorder::{Options, Recorder, Recording, Screen};
use crate::selftest::Test;
use crate::settings::{Settings, Size};
use crate::sound::Source;
use crate::system::{self, Display, Item};
use crate::view::{self, Id, Theme, Touch, Ui};
use crate::writer::{self, Encoding};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Main,
    Bar,
    Countdown,
    Finished,
    Camera,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Countdown(u32),
    /// The countdown is over and the capture is about to run.
    Starting,
    Recording,
    Paused,
    Saving,
}

impl Phase {
    fn is_live(self) -> bool {
        matches!(self, Phase::Recording | Phase::Paused)
    }
}

pub enum Event {
    Paint(Kind),
    Mouse(Kind, Option<(i32, i32)>),
    Down(Kind),
    Up(Kind),
    Key(Kind, VIRTUAL_KEY),
    Close(Kind),
    Scale(Kind),
    CameraSize,
    /// Another copy of Recoon was started.
    Again,
    Activated,
    DevicesChanged,
    DisplaysChanged,
    LookChanged,
    Timer(usize),
    HotKey(i32),
    Tray,
    TrayMenu,
    TrayLost,
    SessionEnds,
    Chosen(Choice),
    // From other threads.
    Devices(Found),
    Camera(u32, News),
    Prepared(std::result::Result<Encoding, String>),
    Started(std::result::Result<Recorder, String>),
    Finished(std::result::Result<Recording, String>, Option<Picture>, bool),
    Interrupted,
}

/// A line in one of the menus.
#[derive(Clone, Debug)]
pub enum Choice {
    Screen(Screen),
    Camera(String),
    Microphone(String),
    FrameRate(u32),
    Toggle,
    Pause,
    Home,
    Folder,
    Quit,
}

pub struct Found {
    cameras: Vec<Device>,
    microphones: Vec<Device>,
    blocked: (bool, bool),
}

struct Popup {
    window: HWND,
    x: i32,
    y: i32,
    right: bool,
    items: Vec<Item<Choice>>,
}

const WAKE: u32 = WM_APP;
const TRAY: u32 = WM_APP + 1;
const AGAIN: u32 = WM_APP + 2;

const COUNT: usize = 1;
const TICK: usize = 2;
const LOOK_AGAIN: usize = 3;
pub const TEST: usize = 4;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// The bar's buttons in pixels. Everything else on the bar drags it.
    static BUTTONS: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
}
static MAIL: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static MAIN: AtomicIsize = AtomicIsize::new(0);

/// Hands an event to the app from another thread.
pub fn post(event: Event) {
    MAIL.lock().unwrap().push_back(event);
    let main = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
    let _ = unsafe { PostMessageW(Some(main), WAKE, WPARAM(0), LPARAM(0)) };
}

/// The lock ends here, so that handling an event can post another.
fn next_mail() -> Option<Event> {
    MAIL.lock().unwrap().pop_front()
}

/// Handles an event, and those that it causes, one after another. Windows calls the window
/// procedure again from inside many functions; then the event waits here for its turn.
fn send(event: Event) {
    QUEUE.with_borrow_mut(|q| q.push_back(event));
    if BUSY.get() {
        return;
    }
    BUSY.set(true);
    while let Some(event) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
        let popup = APP.with_borrow_mut(|app| app.as_mut().and_then(|app| app.handle(event)));
        if let Some(p) = popup {
            // The menu runs its own message loop. Recoon goes on behind it.
            BUSY.set(false);
            let chosen = system::menu(p.window, &p.items, p.x, p.y, p.right);
            BUSY.set(true);
            if let Some(choice) = chosen {
                QUEUE.with_borrow_mut(|q| q.push_back(Event::Chosen(choice)));
            }
        }
    }
    BUSY.set(false);
}

struct Window {
    hwnd: HWND,
    surface: Option<Surface>,
    touch: Touch,
    places: Vec<(Rect, Id)>,
}

impl Window {
    fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0
    }

    fn hide(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// Shows the window without taking the keyboard from the app in front.
    fn float(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
    }

    fn front(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if IsIconic(self.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    /// Keeps the window out of every capture of the screen, or lets it in again.
    fn leave_out(&self, out: bool) {
        let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, if out { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
    }

    fn put(&self, x: i32, y: i32, w: i32, h: i32) {
        let _ = unsafe { SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    fn rect(&self) -> RECT {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        r
    }

    /// Changes the size of what is inside the window's frame.
    fn resize_inside(&self, w: f32, h: f32, centre_on: Option<&Display>) {
        let scale = centre_on.map_or_else(|| self.scale(), |d| d.scale);
        let mut r = RECT { left: 0, top: 0, right: (w * scale).round() as i32, bottom: (h * scale).round() as i32 };
        unsafe {
            let (style, more) = (GetWindowLongW(self.hwnd, GWL_STYLE), GetWindowLongW(self.hwnd, GWL_EXSTYLE));
            let _ = AdjustWindowRectExForDpi(&mut r, WINDOW_STYLE(style as u32), false, WINDOW_EX_STYLE(more as u32), (96.0 * scale) as u32);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            match centre_on {
                Some(d) => self.put(d.work.left + (d.work.right - d.work.left - w) / 2,
                                    (d.work.top + (d.work.bottom - d.work.top - h) / 2).max(d.work.top), w, h),
                None => {
                    // A window that grows moves up, so that it never runs under the taskbar.
                    let (mut now, mut info) = (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
                    let _ = GetWindowRect(self.hwnd, &mut now);
                    let known = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool();
                    let top = if known && h > now.bottom - now.top { now.top.min(info.rcWork.bottom - h).max(info.rcWork.top) } else { now.top };
                    let _ = SetWindowPos(self.hwnd, None, now.left, top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
        }
    }
}

/// The video that was just recorded.
struct Done {
    recording: Recording,
    name: String,
    details: String,
    /// The details are something that went wrong.
    warning: bool,
    picture: Option<Picture>,
    copied: bool,
}

pub struct App {
    graphics: Option<Graphics>,
    windows: Vec<Window>,
    theme: Theme,
    logo: Option<(Vec<u8>, u32)>,
    settings: Settings,
    phase: Phase,
    displays: Vec<Display>,
    chosen: Option<Screen>,
    cameras: Vec<Device>,
    microphones: Vec<Device>,
    blocked: (bool, bool),
    problem: Option<String>,
    camera_failed: bool,
    recent: Vec<String>,
    shortcut: bool,
    camera: Option<Camera>,
    /// Counts the cameras, so that news from an earlier one can be told apart.
    turn: u32,
    glass: Option<(Glass, (u32, u32), f32)>,
    encoding: Option<((Screen, u32, u32, u32), Encoding)>,
    recorder: Option<Recorder>,
    saving: Option<JoinHandle<()>>,
    done: Option<Done>,
    quitting: bool,
    /// The capture ended before the app heard that it had begun.
    interrupted: bool,
    /// The last words of the icon by the clock.
    told: String,
    /// This recording has a microphone.
    listening: bool,
    pub test: Option<Test>,
}

/// Where videos go.
pub fn folder() -> PathBuf {
    system::videos().join("Recoon")
}

impl App {
    fn window(&self, kind: Kind) -> &Window {
        &self.windows[kind as usize]
    }

    fn display(&self) -> Option<&Display> {
        self.displays.iter().find(|d| Some(d.screen) == self.chosen).or(self.displays.first())
    }

    fn handle(&mut self, event: Event) -> Option<Popup> {
        match event {
            Event::Paint(kind) => self.paint(kind),
            Event::Mouse(kind, at) => self.mouse(kind, at),
            Event::Down(kind) => {
                let touch = &mut self.windows[kind as usize].touch;
                touch.down = touch.over;
                touch.focus = None;
                self.paint(kind);
            }
            Event::Up(kind) => {
                let touch = &mut self.windows[kind as usize].touch;
                let pressed = touch.down.take().filter(|id| touch.over == Some(*id));
                self.paint(kind);
                return pressed.and_then(|id| self.pressed(id));
            }
            Event::Key(kind, key) => return self.key(kind, key),
            Event::Close(Kind::Finished) => self.close_finished(),
            Event::Close(_) => self.quit(),
            Event::Scale(kind) => self.rescaled(kind),
            Event::CameraSize => {
                self.settings.size = self.settings.size.next();
                self.settings_changed();
                self.size_camera(None);
            }
            Event::Again => match self.phase {
                Phase::Idle if self.window(Kind::Finished).is_visible() => self.window(Kind::Finished).front(),
                Phase::Idle => self.show_main(),
                _ => {}
            },
            Event::Activated => self.look_for_devices(),
            Event::DevicesChanged => self.timer(LOOK_AGAIN, 600),
            Event::DisplaysChanged => self.find_displays(),
            Event::LookChanged => self.follow_look(),
            Event::Timer(COUNT) => self.count(),
            Event::Timer(TICK) => {
                self.paint(Kind::Bar);
                let tip = self.tip();
                if tip != self.told {
                    self.told = tip;
                    self.tray(NIM_MODIFY);
                }
            }
            Event::Timer(LOOK_AGAIN) => {
                self.stop_timer(LOOK_AGAIN);
                self.look_for_devices();
            }
            Event::Timer(TEST) => crate::selftest::step(self),
            Event::Timer(_) => {}
            Event::HotKey(1) => self.toggle(),
            Event::HotKey(_) => self.toggle_pause(),
            Event::Tray => {
                if self.phase == Phase::Idle {
                    return self.handle(Event::Again);
                }
                return self.tray_menu();
            }
            Event::TrayMenu => return self.tray_menu(),
            Event::TrayLost => self.tray(NIM_ADD),
            Event::SessionEnds => self.save_now(),
            Event::Chosen(choice) => self.choose(choice),
            Event::Devices(found) => self.found(found),
            Event::Camera(turn, news) if turn == self.turn => self.camera_news(news),
            Event::Camera(..) => {}
            Event::Prepared(encoding) => self.prepared(encoding),
            Event::Started(recorder) => self.started(recorder),
            Event::Finished(recording, picture, discard) => self.finished(recording, picture, discard),
            Event::Interrupted if self.phase == Phase::Starting => self.interrupted = true,
            Event::Interrupted => self.stop(false),
        }
        None
    }

    // Painting

    fn draw(&self, kind: Kind, ui: &mut Ui) -> f32 {
        let s = &self.settings;
        match kind {
            Kind::Main => {
                let failed = "The camera did not start. Another app may be using it.";
                let named = |list: &[Device], id: &str| pick(list, id).map_or("", |d| d.name.as_str()).to_string();
                view::main(ui, &view::Main {
                    settings: s,
                    logo: self.logo.as_ref(),
                    screen: self.display().map_or("No display", |d| &d.name),
                    cameras: !self.cameras.is_empty(),
                    camera: &named(&self.cameras, &s.camera),
                    camera_blocked: self.blocked.0,
                    microphones: !self.microphones.is_empty(),
                    microphone: &named(&self.microphones, &s.microphone),
                    microphone_blocked: self.blocked.1,
                    problem: self.problem.as_deref().or((self.camera_failed && !self.blocked.0 && s.camera_on).then_some(failed)),
                    saving: self.phase == Phase::Saving,
                    shortcut: self.shortcut,
                    recent: &self.recent,
                })
            }
            Kind::Bar => {
                let seconds = self.recorder.as_ref().map_or(self.test.as_ref().map_or(0.0, |t| t.seconds), Recorder::elapsed);
                view::bar(ui, seconds, self.phase == Phase::Paused, self.phase == Phase::Saving);
                view::BAR.1
            }
            Kind::Countdown => {
                view::countdown(ui, if let Phase::Countdown(n) = self.phase { n } else { 1 });
                view::COUNTDOWN
            }
            Kind::Finished => {
                let Some(d) = &self.done else { return 100.0 };
                // Safety: any four bytes are a pixel.
                let bytes = |p: &Picture| unsafe { std::slice::from_raw_parts(p.pixels.as_ptr().cast::<u8>(), p.pixels.len() * 4) }.to_vec();
                let pixels = d.picture.as_ref().map(|p| (bytes(p), p.width as u32, p.height as u32));
                view::finished(ui, &view::Finished {
                    name: &d.name,
                    details: &d.details,
                    warning: d.warning,
                    picture: pixels.as_ref().map(|(b, w, h)| (b.as_slice(), *w, *h)),
                    size: fit(d.recording.width, d.recording.height),
                    copied: d.copied,
                })
            }
            Kind::Camera => 0.0,
        }
    }

    fn measure(&self, kind: Kind) -> f32 {
        let Some(graphics) = &self.graphics else { return 400.0 };
        self.draw(kind, &mut Ui { graphics, canvas: None, theme: &self.theme, touch: Touch::default(), places: Vec::new() })
    }

    fn paint(&mut self, kind: Kind) {
        if kind == Kind::Camera || !self.window(kind).is_visible() {
            return;
        }
        // The graphics card can go away, for example when its driver is updated. Then start afresh.
        for _ in 0..2 {
            if self.graphics.is_none() {
                self.windows.iter_mut().for_each(|w| w.surface = None);
                self.graphics = Graphics::new().ok();
            }
            if self.try_paint(kind).is_ok() {
                return;
            }
            self.graphics = None;
        }
    }

    fn try_paint(&mut self, kind: Kind) -> Result<()> {
        let mut r = RECT::default();
        unsafe { GetClientRect(self.window(kind).hwnd, &mut r)? };
        let (w, h, scale) = (r.right.max(1) as u32, r.bottom.max(1) as u32, self.window(kind).scale());
        let Some(graphics) = &self.graphics else { return Ok(()) };
        let window = &mut self.windows[kind as usize];
        let mut surface = match window.surface.take() {
            Some(surface) => surface,
            None => Surface::new(graphics, window.hwnd, w, h)?,
        };
        let graphics = self.graphics.as_ref().unwrap();
        let touch = self.window(kind).touch;
        let mut places = Vec::new();
        surface.paint(graphics, w, h, scale, |canvas| {
            let mut ui = Ui { graphics, canvas: Some(canvas), theme: &self.theme, touch, places: Vec::new() };
            self.draw(kind, &mut ui);
            places = ui.places;
        })?;
        if kind == Kind::Bar {
            BUTTONS.set(places.iter().map(|(r, _)| Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale)).collect());
        }
        let window = &mut self.windows[kind as usize];
        window.surface = Some(surface);
        window.places = places;
        Ok(())
    }

    /// Gives the main window the height of what is in it.
    fn fit_main(&mut self) {
        let height = self.measure(Kind::Main);
        self.window(Kind::Main).resize_inside(view::MAIN_WIDTH, height, None);
        self.paint(Kind::Main);
    }

    /// Draws a window for the self-test: pixels (blue, green, red, alpha), width and height.
    pub fn picture(&self, kind: Kind, scale: f32) -> Option<(Vec<u8>, u32, u32)> {
        let (w, h) = match kind {
            Kind::Main => (view::MAIN_WIDTH, self.measure(kind)),
            Kind::Bar => view::BAR,
            Kind::Countdown => (view::COUNTDOWN, view::COUNTDOWN),
            _ => (view::FINISHED_WIDTH, self.measure(kind)),
        };
        let (w, h) = ((w * scale).round() as u32, (h * scale).round() as u32);
        let graphics = self.graphics.as_ref()?;
        let pixels = graphics.picture(w, h, scale, |canvas| {
            self.draw(kind, &mut Ui { graphics, canvas: Some(canvas), theme: &self.theme, touch: Touch::default(), places: Vec::new() });
        });
        Some((pixels.ok()?, w, h))
    }

    pub fn load_logo(&mut self, scale: f32) {
        self.logo = system::logo((40.0 * scale).round() as u32);
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.theme = Theme::new(dark, system::look(Some(dark)).1);
    }

    fn follow_look(&mut self) {
        let (dark, accent) = system::look(self.test.as_ref().and_then(|t| t.dark));
        self.theme = Theme::new(dark, accent);
        for kind in [Kind::Main, Kind::Finished] {
            let window = self.window(kind).hwnd;
            let (dark, caption) = (windows::core::BOOL::from(dark), self.theme.caption());
            unsafe {
                let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
                let _ = DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, (&raw const caption).cast(), 4);
            }
        }
        for kind in [Kind::Main, Kind::Bar, Kind::Finished] {
            self.paint(kind);
        }
    }

    // Mouse and keyboard

    fn mouse(&mut self, kind: Kind, at: Option<(i32, i32)>) {
        let scale = self.window(kind).scale();
        let window = &mut self.windows[kind as usize];
        let over = at.and_then(|(x, y)| {
            window.places.iter().find(|(r, _)| r.contains(x as f32 / scale, y as f32 / scale)).map(|(_, id)| *id)
        });
        if window.touch.over != over {
            window.touch.over = over;
            self.paint(kind);
        }
    }

    fn key(&mut self, kind: Kind, key: VIRTUAL_KEY) -> Option<Popup> {
        let window = &mut self.windows[kind as usize];
        match key {
            VK_TAB if !window.places.is_empty() => {
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let count = window.places.len();
                let now = window.touch.focus.and_then(|id| window.places.iter().position(|(_, i)| *i == id));
                let next = match now {
                    Some(i) => (i + if back { count - 1 } else { 1 }) % count,
                    None => if back { count - 1 } else { 0 },
                };
                window.touch.focus = Some(window.places[next].1);
                self.paint(kind);
            }
            VK_SPACE | VK_RETURN => {
                let usual = if key == VK_SPACE { None } else if kind == Kind::Main { Some(Id::Record) } else { Some(Id::Open) };
                if let Some(id) = window.touch.focus.or(usual) {
                    return self.pressed(id);
                }
            }
            VK_ESCAPE if kind == Kind::Finished => self.close_finished(),
            _ => {}
        }
        None
    }

    fn pressed(&mut self, id: Id) -> Option<Popup> {
        match id {
            Id::Screen => {
                let chosen = self.display().map(|d| d.screen);
                let items = self.displays.iter()
                    .map(|d| Item { text: d.name.clone(), ticked: Some(d.screen) == chosen, choice: Some(Choice::Screen(d.screen)) }).collect();
                return Some(self.list(id, items));
            }
            Id::CameraChoice => {
                let chosen = pick(&self.cameras, &self.settings.camera).map(|d| &d.id);
                let items = self.cameras.iter()
                    .map(|d| Item { text: d.name.clone(), ticked: Some(&d.id) == chosen, choice: Some(Choice::Camera(d.id.clone())) }).collect();
                return Some(self.list(id, items));
            }
            Id::MicrophoneChoice => {
                let chosen = pick(&self.microphones, &self.settings.microphone).map(|d| &d.id);
                let items = self.microphones.iter()
                    .map(|d| Item { text: d.name.clone(), ticked: Some(&d.id) == chosen, choice: Some(Choice::Microphone(d.id.clone())) }).collect();
                return Some(self.list(id, items));
            }
            Id::FrameRate => {
                let items = [60, 30].map(|fps| Item { text: format!("{fps} fps"), ticked: fps == self.settings.fps, choice: Some(Choice::FrameRate(fps)) });
                return Some(self.list(id, items.into()));
            }
            Id::Camera => {
                self.settings.camera_on = !self.settings.camera_on;
                self.settings_changed();
                self.update_camera();
            }
            Id::Size(size) => {
                self.settings.size = size;
                self.settings_changed();
                self.size_camera(None);
            }
            Id::Mirror => {
                self.settings.mirrored = !self.settings.mirrored;
                self.settings_changed();
                self.size_camera(None);
            }
            Id::Microphone => {
                self.settings.microphone_on = !self.settings.microphone_on;
                self.settings_changed();
            }
            Id::ComputerSound => {
                self.settings.computer_sound = !self.settings.computer_sound;
                self.settings_changed();
            }
            Id::AllowCamera => system::open(&"ms-settings:privacy-webcam".into()),
            Id::AllowMicrophone => system::open(&"ms-settings:privacy-microphone".into()),
            Id::Record | Id::Stop => self.toggle(),
            Id::Pause => self.toggle_pause(),
            Id::Discard => self.stop(true),
            Id::Folder => self.choose(Choice::Folder),
            Id::Recent(i) => {
                if let Some(name) = self.recent.get(i) {
                    system::open(&HSTRING::from(folder().join(format!("{name}.mp4")).as_path()));
                }
            }
            Id::Open | Id::Show | Id::Copy | Id::Recycle => self.use_video(id),
        }
        None
    }

    /// A menu under a button of the main window.
    fn list(&self, id: Id, items: Vec<Item<Choice>>) -> Popup {
        let window = self.window(Kind::Main);
        let r = window.places.iter().find(|(_, i)| *i == id).map(|(r, _)| *r).unwrap_or_default();
        let scale = window.scale();
        let mut at = POINT { x: (r.right() * scale) as i32, y: ((r.y + r.h + 2.0) * scale) as i32 };
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(window.hwnd, &mut at) };
        Popup { window: window.hwnd, x: at.x, y: at.y, right: true, items }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Screen(screen) => {
                self.chosen = Some(screen);
                self.place_camera();
                self.paint(Kind::Main);
            }
            Choice::Camera(id) => {
                self.settings.camera = id;
                self.settings_changed();
                self.update_camera();
            }
            Choice::Microphone(id) => {
                self.settings.microphone = id;
                self.settings_changed();
            }
            Choice::FrameRate(fps) => {
                self.settings.fps = fps;
                self.settings_changed();
            }
            Choice::Toggle => self.toggle(),
            Choice::Pause => self.toggle_pause(),
            Choice::Home => {
                self.handle(Event::Again);
            }
            Choice::Folder => {
                let _ = std::fs::create_dir_all(folder());
                system::open(&HSTRING::from(folder().as_path()));
            }
            Choice::Quit => self.quit(),
        }
    }

    fn settings_changed(&mut self) {
        if self.test.is_none() {
            self.settings.save();
        }
        self.fit_main();
    }

    // The icon by the clock

    fn tray(&self, what: NOTIFY_ICON_MESSAGE) {
        if self.test.is_some() {
            return;
        }
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window(Kind::Main).hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: icon(unsafe { GetSystemMetrics(SM_CXSMICON) }),
            ..Default::default()
        };
        for (to, from) in data.szTip.iter_mut().zip(self.tip().encode_utf16()) {
            *to = from;
        }
        let _ = unsafe { Shell_NotifyIconW(what, &data) };
        let _ = unsafe { DestroyIcon(data.hIcon) };
    }

    /// What the icon says when the mouse is over it.
    fn tip(&self) -> String {
        self.recorder.as_ref().map_or("Recoon".into(), |r| format!("Recoon {}", clock::text(r.elapsed())))
    }

    fn tray_menu(&self) -> Option<Popup> {
        let line = |text: &str, choice| Item { text: text.into(), ticked: false, choice: Some(choice) };
        let gap = || Item { text: String::new(), ticked: false, choice: None };
        let live = self.phase.is_live();
        let mut items = vec![line(if live { "Stop and Save\tCtrl+Alt+R" } else { "Record\tCtrl+Alt+R" }, Choice::Toggle)];
        if live {
            items.push(line(if self.phase == Phase::Paused { "Resume\tCtrl+Alt+P" } else { "Pause\tCtrl+Alt+P" }, Choice::Pause));
        }
        items.push(gap());
        if !live {
            items.push(line("Open Recoon", Choice::Home));
        }
        items.push(line("Open Recordings Folder", Choice::Folder));
        items.push(gap());
        items.push(line("Quit Recoon", Choice::Quit));
        let mut at = POINT::default();
        let _ = unsafe { GetCursorPos(&mut at) };
        Some(Popup { window: self.window(Kind::Main).hwnd, x: at.x, y: at.y, right: false, items })
    }

    // Screens, cameras and microphones

    fn find_displays(&mut self) {
        self.displays = system::displays();
        let before = self.chosen;
        if !self.displays.iter().any(|d| Some(d.screen) == self.chosen) {
            self.chosen = self.displays.first().map(|d| d.screen);
        }
        if before != self.chosen {
            self.place_camera();
        }
        self.paint(Kind::Main);
    }

    /// Asks Windows in the background, because a slow camera driver can take seconds.
    fn look_for_devices(&mut self) {
        if self.phase != Phase::Idle {
            return;
        }
        self.recent = recent();
        std::thread::spawn(|| {
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            post(Event::Devices(Found { cameras: camera::list(), microphones: system::microphones(), blocked: system::blocked() }));
        });
    }

    fn found(&mut self, found: Found) {
        (self.cameras, self.microphones, self.blocked) = (found.cameras, found.microphones, found.blocked);
        if let Some(Test { feed: Some(_), .. }) = &self.test {
            self.cameras = vec![Device { id: "test".into(), name: "Test camera".into() }];
        }
        self.update_camera();
        self.fit_main();
    }

    fn update_camera(&mut self) {
        let feed = match (&self.test, pick(&self.cameras, &self.settings.camera)) {
            (Some(Test { feed, .. }), _) => feed.clone(),
            (None, Some(device)) if self.settings.camera_on && !self.blocked.0 => Some(Feed::Device(device.id.clone())),
            _ => None,
        };
        if self.camera.as_ref().map(|c| &c.feed) != feed.as_ref() {
            self.turn += 1;
            self.camera_failed = false;
            let (turn, before) = (self.turn, self.camera.take());
            self.camera = feed.map(|feed| Camera::start(feed, before, move |news| post(Event::Camera(turn, news))));
        }
        if self.camera.is_some() {
            if !self.window(Kind::Camera).is_visible() {
                self.place_camera();
                self.window(Kind::Camera).float();
            }
            self.size_camera(None);
        } else {
            self.window(Kind::Camera).hide();
        }
    }

    fn camera_news(&mut self, news: News) {
        match news {
            News::Picture => {
                if std::mem::take(&mut self.camera_failed) {
                    self.fit_main();
                }
                let picture = self.camera.as_ref().and_then(Camera::newest);
                if let (Some(picture), Some((glass, size, _))) = (picture, &mut self.glass)
                    && (picture.width as u32, picture.height as u32) == *size
                {
                    glass.show(self.windows[Kind::Camera as usize].hwnd, Some(&picture), None);
                }
            }
            News::Blocked => {
                self.blocked.0 = true;
                self.fit_main();
            }
            News::Failed => {
                self.camera_failed = true;
                self.fit_main();
            }
        }
    }

    /// Puts the camera in the bottom left corner of the chosen screen.
    fn place_camera(&mut self) {
        let Some(d) = self.display().cloned() else { return };
        let h = (self.settings.size.units().1 * d.scale).round() as i32;
        let gap = (28.0 * d.scale).round() as i32;
        self.size_camera(Some((d.work.left + gap, d.work.bottom - gap - h, d.scale)));
    }

    /// Gives the camera its size. It grows from the corner nearest to the edge of the screen, so
    /// it never slides off. `place` is a new place and scale for it.
    fn size_camera(&mut self, place: Option<(i32, i32, f32)>) {
        let hwnd = self.window(Kind::Camera).hwnd;
        let scale = place.map_or_else(|| self.window(Kind::Camera).scale(), |p| p.2);
        let units = self.settings.size.units();
        let (w, h) = ((units.0 * scale).round() as u32, (units.1 * scale).round() as u32);
        if let Some(camera) = &self.camera {
            camera.look(w, h, self.settings.mirrored);
        }
        let old = self.glass.as_ref().map(|g| (g.1, g.2));
        if old == Some(((w, h), scale)) && place.is_none() {
            return;
        }
        let margin = |scale: f32| (camera::MARGIN as f32 * scale).round() as i32;
        let at = match (place, old) {
            (Some((x, y, _)), _) => Some((x, y)),
            (None, Some(((old_w, old_h), old_scale))) => {
                let r = self.window(Kind::Camera).rect();
                let (mut x, mut y) = (r.left + margin(old_scale), r.top + margin(old_scale));
                let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                if let Some(d) = self.displays.iter().find(|d| d.screen.0 == monitor.0 as isize) {
                    let (old_w, old_h) = (old_w as i32, old_h as i32);
                    if x * 2 + old_w > d.work.left + d.work.right {
                        x += old_w - w as i32;
                    }
                    if y * 2 + old_h > d.work.top + d.work.bottom {
                        y += old_h - h as i32;
                    }
                }
                Some((x, y))
            }
            (None, None) => None,
        };
        let Ok(mut glass) = Glass::new(w, h, scale) else { return };
        // The last picture fills the new size until the camera sends one that fits.
        let picture = self.camera.as_ref().and_then(Camera::newest).map(|p| p.scaled(w as usize, h as usize));
        glass.show(hwnd, picture.as_ref(), at.map(|(x, y)| (x - margin(scale), y - margin(scale))));
        self.glass = Some((glass, (w, h), scale));
    }

    fn rescaled(&mut self, kind: Kind) {
        match kind {
            Kind::Main => {
                self.load_logo(self.window(kind).scale());
                self.fit_main();
            }
            Kind::Finished => {
                let height = self.measure(kind);
                self.window(kind).resize_inside(view::FINISHED_WIDTH, height, None);
                self.paint(kind);
            }
            Kind::Camera => self.size_camera(None),
            Kind::Bar | Kind::Countdown => {
                let (w, h) = if kind == Kind::Bar { view::BAR } else { (view::COUNTDOWN, view::COUNTDOWN) };
                let scale = self.window(kind).scale();
                let r = self.window(kind).rect();
                self.window(kind).put(r.left, r.top, (w * scale).round() as i32, (h * scale).round() as i32);
                self.paint(kind);
            }
        }
    }

    // Recording

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn toggle(&mut self) {
        match self.phase {
            Phase::Idle => self.begin(),
            Phase::Countdown(_) => {
                self.stop_timer(COUNT);
                self.go_idle();
            }
            Phase::Recording | Phase::Paused => self.stop(false),
            Phase::Starting | Phase::Saving => {}
        }
    }

    pub fn toggle_pause(&mut self) {
        let Some(recorder) = &self.recorder else { return };
        match self.phase {
            Phase::Recording => {
                recorder.pause();
                self.phase = Phase::Paused;
            }
            Phase::Paused => {
                recorder.resume();
                self.phase = Phase::Recording;
            }
            _ => {}
        }
        self.paint(Kind::Bar);
    }

    fn begin(&mut self) {
        self.problem = None;
        self.find_displays();
        let Some(display) = self.display().cloned() else { return self.fail("No display is connected.") };
        let videos = if self.test.is_some() { std::env::temp_dir() } else { system::videos() };
        if system::free_space(&videos).is_some_and(|free| free < 2_000_000_000) {
            return self.fail("Less than 2 GB is free on this PC. Free some space, then record.");
        }
        if self.done.is_some() {
            self.done = None;
            self.window(Kind::Finished).hide();
        }
        let main = self.window(Kind::Main);
        main.leave_out(self.leaves_out());
        if self.test.is_none() {
            main.hide();
        }

        // Finds out during the countdown how this PC encodes a screen of this size.
        let fps = self.settings.fps;
        match display.screen.pixels() {
            Ok((w, h)) => {
                let key = (display.screen, w, h, fps);
                if self.encoding.is_none_or(|(k, _)| k != key) {
                    self.encoding = None;
                    std::thread::spawn(move || {
                        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
                        post(Event::Prepared(writer::choose(&recoon_core::picture::plan(w, h, fps), fps)));
                    });
                }
            }
            Err(e) => return self.fail(&format!("Recording did not start. {}", e.message())),
        }

        self.phase = Phase::Countdown(3);
        let window = self.window(Kind::Countdown);
        let side = (view::COUNTDOWN * display.scale).round() as i32;
        let w = display.work;
        window.put((w.left + w.right - side) / 2, (w.top + w.bottom - side) / 2, side, side);
        window.float();
        self.paint(Kind::Countdown);
        self.timer(COUNT, 1000);
    }

    fn count(&mut self) {
        match self.phase {
            Phase::Countdown(n) if n > 1 => {
                self.phase = Phase::Countdown(n - 1);
                self.paint(Kind::Countdown);
            }
            Phase::Countdown(_) => {
                self.stop_timer(COUNT);
                self.window(Kind::Countdown).hide();
                self.phase = Phase::Starting;
                self.launch();
            }
            _ => self.stop_timer(COUNT),
        }
    }

    fn prepared(&mut self, encoding: std::result::Result<Encoding, String>) {
        match encoding {
            Ok(encoding) => {
                if let Some(d) = self.display()
                    && let Ok((w, h)) = d.screen.pixels()
                {
                    self.encoding = Some(((d.screen, w, h, self.settings.fps), encoding));
                }
                if self.phase == Phase::Starting {
                    self.launch();
                }
            }
            Err(why) if self.phase != Phase::Idle => {
                self.stop_timer(COUNT);
                self.fail(&why);
            }
            Err(_) => {}
        }
    }

    /// Starts the capture, once the countdown is over and the encoding is known.
    fn launch(&mut self) {
        let (Some(((screen, ..), encoding)), true) = (self.encoding, self.recorder.is_none()) else { return };
        let output = match &self.test {
            Some(test) => test.output.clone(),
            None => {
                let _ = std::fs::create_dir_all(folder());
                let t = unsafe { GetLocalTime() };
                folder().join(format!("Recoon {:04}-{:02}-{:02} at {:02}.{:02}.{:02}.mp4", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond))
            }
        };
        let s = &self.settings;
        let mut sources = Vec::new();
        if s.computer_sound {
            sources.push(Source::Computer);
        }
        if self.test.as_ref().is_some_and(|t| t.beep) {
            sources.push(Source::Beep);
        } else if s.microphone_on
            && !self.blocked.1
            && let Some(device) = pick(&self.microphones, &s.microphone)
        {
            sources.push(Source::Microphone(device.id.clone()));
        }
        self.listening = sources.iter().any(|s| matches!(s, Source::Microphone(_)));
        let options = Options { screen, output, fps: s.fps, sources, encoding };
        std::thread::spawn(move || post(Event::Started(Recorder::start(options, || post(Event::Interrupted)))));
    }

    fn started(&mut self, recorder: std::result::Result<Recorder, String>) {
        match recorder {
            Ok(recorder) => {
                self.recorder = Some(recorder);
                self.phase = Phase::Recording;
                unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
                if let Some(d) = self.display() {
                    let (w, h) = ((view::BAR.0 * d.scale).round() as i32, (view::BAR.1 * d.scale).round() as i32);
                    let gap = (12.0 * d.scale).round() as i32;
                    self.window(Kind::Bar).put((d.work.left + d.work.right - w) / 2, d.work.bottom - h - gap, w, h);
                }
                self.window(Kind::Bar).float();
                self.paint(Kind::Bar);
                self.timer(TICK, 250);
                if std::mem::take(&mut self.interrupted) || self.quitting {
                    self.stop(false);
                }
            }
            Err(why) => self.fail(&format!("Recording did not start. {why}")),
        }
    }

    pub fn stop(&mut self, discard: bool) {
        let Some(recorder) = self.recorder.take() else { return };
        self.phase = Phase::Saving;
        self.stop_timer(TICK);
        self.paint(Kind::Bar);
        let scale = self.window(Kind::Main).scale();
        self.saving = Some(std::thread::spawn(move || {
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let recording = recorder.stop();
            let picture = match &recording {
                Ok(r) if !discard => {
                    let (w, h) = fit(r.width, r.height);
                    camera::first_picture(&r.path, (w * scale).round() as usize, (h * scale).round() as usize)
                }
                _ => None,
            };
            post(Event::Finished(recording, picture, discard));
        }));
    }

    fn finished(&mut self, recording: std::result::Result<Recording, String>, picture: Option<Picture>, discard: bool) {
        self.saving = None;
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        if self.test.is_some() {
            crate::selftest::finished(self, &recording);
        }
        match recording {
            Ok(r) if discard => {
                if !system::recycle(&r.path) {
                    self.problem = Some("The video could not be moved to the Recycle Bin. It is still in your Videos folder.".into());
                }
            }
            Ok(r) if !self.quitting => {
                let size = std::fs::metadata(&r.path).map_or(0, |m| m.len());
                let silent = self.listening && r.heard[1] == 0;
                self.done = Some(Done {
                    name: r.path.file_stem().unwrap_or_default().to_string_lossy().into(),
                    details: if silent {
                        "The microphone sent no sound.".into()
                    } else {
                        format!("{}, {} × {}, {}", clock::text(r.seconds), r.width, r.height, bytes(size))
                    },
                    warning: silent,
                    recording: r,
                    picture,
                    copied: false,
                });
            }
            Ok(_) => {}
            Err(why) => self.problem = Some(why),
        }
        self.go_idle();
    }

    fn fail(&mut self, why: &str) {
        self.problem = Some(why.into());
        if let Some(test) = &mut self.test {
            test.failed(why);
            self.quitting = true;
        }
        self.go_idle();
    }

    fn go_idle(&mut self) {
        self.phase = Phase::Idle;
        self.window(Kind::Countdown).hide();
        self.window(Kind::Bar).hide();
        self.window(Kind::Main).leave_out(false);
        self.tray(NIM_MODIFY);
        if self.quitting {
            return self.quit();
        }
        self.look_for_devices();
        if self.done.is_some() {
            if let Some(d) = self.display().cloned() {
                let height = self.measure(Kind::Finished);
                self.window(Kind::Finished).resize_inside(view::FINISHED_WIDTH, height, Some(&d));
            }
            self.window(Kind::Finished).front();
            self.paint(Kind::Finished);
        } else {
            self.show_main();
        }
    }

    fn show_main(&mut self) {
        self.fit_main();
        self.window(Kind::Main).front();
        self.paint(Kind::Main);
        self.look_for_devices();
    }

    fn close_finished(&mut self) {
        self.done = None;
        self.window(Kind::Finished).hide();
        if self.phase == Phase::Idle {
            self.show_main();
        }
    }

    fn use_video(&mut self, id: Id) {
        let window = self.window(Kind::Finished).hwnd;
        let Some(done) = &mut self.done else { return };
        let path = &done.recording.path;
        match id {
            Id::Open => system::open(&HSTRING::from(path.as_path())),
            Id::Show => system::show_in_folder(path),
            Id::Copy => {
                done.copied = system::copy_file(window, path).is_ok();
                self.paint(Kind::Finished);
            }
            _ => {
                if system::recycle(path) {
                    self.close_finished();
                }
            }
        }
    }

    /// Ends the app. A recording is saved first.
    pub fn quit(&mut self) {
        self.quitting = true;
        match self.phase {
            Phase::Recording | Phase::Paused => self.stop(false),
            Phase::Starting | Phase::Saving => {}
            Phase::Idle | Phase::Countdown(_) => {
                self.tray(NIM_DELETE);
                self.camera = None;
                unsafe { PostQuitMessage(0) };
            }
        }
    }

    /// Windows shuts down or the user signs out: there is no later.
    fn save_now(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            let main = self.window(Kind::Main).hwnd;
            unsafe {
                let _ = ShutdownBlockReasonCreate(main, w!("Saving your recording"));
                let _ = recorder.stop();
                let _ = ShutdownBlockReasonDestroy(main);
            }
        }
        if let Some(saving) = self.saving.take() {
            let _ = saving.join();
        }
        self.phase = Phase::Idle;
    }

    fn leaves_out(&self) -> bool {
        self.test.as_ref().is_none_or(|t| !t.show_all)
    }

    pub fn timer(&self, id: usize, milliseconds: u32) {
        unsafe { SetTimer(Some(self.window(Kind::Main).hwnd), id, milliseconds, None) };
    }

    pub fn stop_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.window(Kind::Main).hwnd), id) };
    }

    /// Where a window is, and whether it is on screen, for the self-test.
    pub fn whereabouts(&self, kind: Kind) -> (bool, RECT) {
        (self.window(kind).is_visible(), self.window(kind).rect())
    }

    /// Moves the main window to the top right, out of the camera's way, for the self-test.
    pub fn step_aside(&self) {
        if let Some(d) = self.display() {
            let r = self.window(Kind::Main).rect();
            self.window(Kind::Main).put(d.work.right - (r.right - r.left) - 8, d.work.top + 8, r.right - r.left, r.bottom - r.top);
        }
    }
}

/// The device with this ID, or else the one that Windows prefers.
fn pick<'a>(list: &'a [Device], id: &str) -> Option<&'a Device> {
    list.iter().find(|d| d.id == id).or(list.first())
}

/// The size of the video's picture in the window after a recording.
fn fit(width: u32, height: u32) -> (f32, f32) {
    let scale = (view::FINISHED_WIDTH / width.max(1) as f32).min(400.0 / height.max(1) as f32);
    ((width as f32 * scale).round(), (height as f32 * scale).round())
}

fn bytes(n: u64) -> String {
    match n as f64 {
        n if n >= 1e9 => format!("{:.2} GB", n / 1e9),
        n if n >= 1e6 => format!("{:.1} MB", n / 1e6),
        n => format!("{:.0} KB", n / 1e3),
    }
}

/// The names of the last three videos.
fn recent() -> Vec<String> {
    let Ok(files) = std::fs::read_dir(folder()) else { return Vec::new() };
    let mut names: Vec<String> = files.flatten().map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
    names.sort_by(|a, b| b.cmp(a));
    names.truncate(3);
    names
}

fn icon(side: i32) -> HICON {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        windows::Win32::UI::Controls::LoadIconWithScaleDown(Some(module.into()), PCWSTR(system::ICON as *const u16), side, side).unwrap_or_default()
    }
}

const CLASS: PCWSTR = w!("Recoon");

/// Opens the running copy instead of a second one.
pub fn is_running() -> bool {
    unsafe {
        match FindWindowW(CLASS, w!("Recoon")) {
            Ok(window) => {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
                PostMessageW(Some(window), AGAIN, WPARAM(0), LPARAM(0)).is_ok()
            }
            Err(_) => false,
        }
    }
}

/// Runs the app until it ends.
pub fn run(test: Option<Test>) -> Result<()> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        system::dark_menus();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);

        let titled = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let floating = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let mut windows = Vec::new();
        for (kind, name, style, more) in [
            (Kind::Main, w!("Recoon"), titled, WS_EX_NOREDIRECTIONBITMAP),
            (Kind::Bar, w!("Recoon Bar"), WS_POPUP, floating | WS_EX_NOREDIRECTIONBITMAP),
            (Kind::Countdown, w!("Recoon Countdown"), WS_POPUP, floating | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_LAYERED),
            (Kind::Finished, w!("Recoon Video"), titled, WS_EX_NOREDIRECTIONBITMAP),
            (Kind::Camera, w!("Recoon Camera"), WS_POPUP, floating | WS_EX_LAYERED),
        ] {
            let hwnd = CreateWindowExW(more, CLASS, name, style, CW_USEDEFAULT, CW_USEDEFAULT, 100, 100, None, None,
                                       Some(module.into()), Some(kind as usize as *const _))?;
            windows.push(Window { hwnd, surface: None, touch: Touch::default(), places: Vec::new() });
        }
        let main = windows[0].hwnd;
        MAIN.store(main.0 as isize, Ordering::Relaxed);
        // The header inside the window already says what this is.
        let quiet = WTA_OPTIONS { dwFlags: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON, dwMask: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON };
        let _ = SetWindowThemeAttribute(main, WTA_NONCLIENT, (&raw const quiet).cast(), size_of::<WTA_OPTIONS>() as u32);

        let keys = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
        let shortcut = test.is_some() || RegisterHotKey(Some(main), 1, keys, 'R' as u32).is_ok();
        if test.is_none() {
            let _ = RegisterHotKey(Some(main), 2, keys, 'P' as u32);
        }

        let mut app = App {
            graphics: Some(Graphics::new()?),
            windows,
            theme: Theme::new(false, 0),
            logo: None,
            settings: match &test {
                Some(t) => Settings { computer_sound: !t.no_computer_sound, microphone_on: !t.no_microphone, ..Settings::default() },
                None => Settings::load(),
            },
            phase: Phase::Idle,
            displays: Vec::new(),
            chosen: None,
            cameras: Vec::new(),
            microphones: Vec::new(),
            blocked: (false, false),
            problem: None,
            camera_failed: false,
            recent: recent(),
            shortcut,
            camera: None,
            turn: 0,
            glass: None,
            encoding: None,
            recorder: None,
            saving: None,
            done: None,
            quitting: false,
            interrupted: false,
            told: String::new(),
            listening: false,
            test,
        };
        for kind in [Kind::Bar, Kind::Countdown] {
            app.window(kind).leave_out(app.leaves_out());
        }
        BUSY.set(true);
        app.follow_look();
        app.find_displays();
        app.load_logo(app.window(Kind::Main).scale());
        let height = app.measure(Kind::Main);
        if let Some(d) = app.displays.first() {
            app.window(Kind::Main).resize_inside(view::MAIN_WIDTH, height, Some(d));
        }
        app.window(Kind::Main).front();
        app.paint(Kind::Main);
        app.look_for_devices();
        app.tray(NIM_ADD);
        if app.test.is_some() {
            app.timer(TEST, 1500);
        }
        APP.set(Some(app));
        BUSY.set(false);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        APP.set(None);
        Ok(())
    }
}

fn point(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    thread_local!(static TASKBAR: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    let kind = match unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } {
        1 => Kind::Main,
        2 => Kind::Bar,
        3 => Kind::Countdown,
        4 => Kind::Finished,
        5 => Kind::Camera,
        _ => {
            if message == WM_NCCREATE {
                // Safety: Windows passes the structure that CreateWindowExW made.
                unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as isize + 1) };
            }
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
    };
    let floats = matches!(kind, Kind::Bar | Kind::Camera | Kind::Countdown);
    let event = match message {
        WM_PAINT => {
            let mut area = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(window, &mut area);
                let _ = EndPaint(window, &area);
            }
            Event::Paint(kind)
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            Event::Mouse(kind, Some(point(l)))
        }
        WM_MOUSELEAVE => Event::Mouse(kind, None),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe { SetCapture(window) };
            Event::Down(kind)
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            Event::Up(kind)
        }
        WM_KEYDOWN => Event::Key(kind, VIRTUAL_KEY(w.0 as u16)),
        WM_MOUSEACTIVATE if floats => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST if kind == Kind::Camera => return LRESULT(HTCAPTION as isize),
        WM_NCHITTEST if kind == Kind::Bar => {
            let (x, y) = point(l);
            let mut at = POINT { x, y };
            let _ = unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(window, &mut at) };
            let button = BUTTONS.with_borrow(|b| b.iter().any(|r| r.contains(at.x as f32, at.y as f32)));
            return LRESULT(if button { HTCLIENT } else { HTCAPTION } as isize);
        }
        WM_NCLBUTTONDBLCLK if kind == Kind::Camera => Event::CameraSize,
        WM_NCLBUTTONDBLCLK if kind == Kind::Bar => return LRESULT(0),
        WM_CLOSE => Event::Close(kind),
        WM_DPICHANGED => {
            if !floats {
                // Safety: Windows passes the rectangle that keeps the window under the mouse.
                let r = unsafe { *(l.0 as *const RECT) };
                let _ = unsafe { SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            }
            Event::Scale(kind)
        }
        WM_ACTIVATE if kind == Kind::Main && w.0 & 0xFFFF != 0 => Event::Activated,
        WM_TIMER => Event::Timer(w.0),
        WM_HOTKEY => Event::HotKey(w.0 as i32),
        WM_DEVICECHANGE if kind == Kind::Main => Event::DevicesChanged,
        WM_DISPLAYCHANGE if kind == Kind::Main => Event::DisplaysChanged,
        WM_SETTINGCHANGE if kind == Kind::Main => Event::LookChanged,
        WM_DWMCOLORIZATIONCOLORCHANGED if kind == Kind::Main => Event::LookChanged,
        WM_QUERYENDSESSION if kind == Kind::Main => {
            send(Event::SessionEnds);
            return LRESULT(1);
        }
        WAKE => {
            while let Some(event) = next_mail() {
                send(event);
            }
            return LRESULT(0);
        }
        AGAIN => Event::Again,
        TRAY => match l.0 as u32 & 0xFFFF {
            WM_LBUTTONUP => Event::Tray,
            WM_RBUTTONUP => Event::TrayMenu,
            _ => return LRESULT(0),
        },
        _ if message == TASKBAR.with(|t| *t) => Event::TrayLost,
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    };
    let pass_on = matches!(event, Event::Activated | Event::DevicesChanged | Event::DisplaysChanged | Event::LookChanged);
    send(event);
    if pass_on { unsafe { DefWindowProcW(window, message, w, l) } } else { LRESULT(0) }
}

/// Fills the windows with examples, for the self-test's pictures.
pub fn sample(app: &mut App, recording: Recording, size: Size, trouble: bool) {
    let device = |name: &str| Device { id: name.into(), name: name.into() };
    app.settings.size = size;
    app.cameras = if trouble { Vec::new() } else { vec![device("Integrated Camera")] };
    app.microphones = vec![device("Microphone Array (Realtek Audio)")];
    app.blocked = (false, trouble);
    app.problem = trouble.then(|| "Less than 2 GB is free on this PC. Free some space, then record.".into());
    app.recent = if trouble { Vec::new() } else { ["Recoon 2026-12-23 at 14.05.09", "Recoon 2026-12-22 at 09.41.00"].map(String::from).into() };
    app.done = Some(Done {
        name: "Recoon 2026-12-23 at 14.05.09".into(),
        details: format!("{}, {} × {}, 48.2 MB", clock::text(recording.seconds), recording.width, recording.height),
        warning: false,
        picture: app.camera.as_ref().and_then(Camera::newest),
        recording,
        copied: false,
    });
}
