//! What each window shows, and where its buttons are. The same code measures, draws and finds
//! what is under the mouse, so the three can never disagree.
use crate::clock;
use crate::draw::{Align, Canvas, Colour, Font, Graphics, Rect, colour, font};
use crate::settings::{Settings, Size};

/// Something that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Id {
    Screen,
    Camera,
    CameraChoice,
    Size(Size),
    Mirror,
    Microphone,
    MicrophoneChoice,
    ComputerSound,
    FrameRate,
    AllowCamera,
    AllowMicrophone,
    Record,
    Folder,
    Recent(usize),
    Pause,
    Stop,
    Discard,
    Open,
    Show,
    Copy,
    Recycle,
}

pub struct Theme {
    back: Colour,
    card: Colour,
    line: Colour,
    text: Colour,
    quiet: Colour,
    control: Colour,
    control_hover: Colour,
    control_edge: Colour,
    accent: Colour,
    on_accent: Colour,
    warn: Colour,
    pub dark: bool,
}

const RED: u32 = 0xFF3B30;

impl Theme {
    /// `accent` is the colour that the user chose in Windows, as 0xRRGGBB, made for this mode.
    pub fn new(dark: bool, accent: u32) -> Theme {
        let c = |rgb| colour(rgb, 1.0);
        if dark {
            Theme {
                back: c(0x202020), card: c(0x2B2B2B), line: colour(0xFFFFFF, 0.07), text: c(0xFFFFFF), quiet: c(0xB4B4B4),
                control: c(0x373737), control_hover: c(0x414141), control_edge: colour(0xFFFFFF, 0.09),
                accent: c(accent), on_accent: c(0x101010), warn: c(0x433519), dark,
            }
        } else {
            Theme {
                back: c(0xF3F3F3), card: c(0xFFFFFF), line: colour(0x000000, 0.07), text: c(0x1B1B1B), quiet: c(0x606060),
                control: c(0xFBFBFB), control_hover: c(0xF0F0F0), control_edge: colour(0x000000, 0.13),
                accent: c(accent), on_accent: c(0xFFFFFF), warn: c(0xFFF4CE), dark,
            }
        }
    }

    /// The colour of a problem in words.
    fn problem(&self) -> Colour {
        colour(if self.dark { 0xFF8078 } else { 0xC42B1C }, 1.0)
    }

    /// The window's background as Windows wants it: 0x00BBGGRR.
    pub fn caption(&self) -> u32 {
        if self.dark { 0x202020 } else { 0xF3F3F3 }
    }
}

/// Where the mouse and the keyboard are.
#[derive(Clone, Copy, Default)]
pub struct Touch {
    pub over: Option<Id>,
    pub down: Option<Id>,
    /// Shown with a ring, once the user moves with the Tab key.
    pub focus: Option<Id>,
}

pub struct Ui<'a> {
    pub graphics: &'a Graphics,
    /// Nothing is drawn without one.
    pub canvas: Option<&'a Canvas<'a>>,
    pub theme: &'a Theme,
    pub touch: Touch,
    pub places: Vec<(Rect, Id)>,
}

const BODY: Font = font(14.0, 400);
const SMALL: Font = font(12.5, 400);
const STRONG: Font = font(14.0, 600);

mod glyph {
    pub const SCREEN: char = '\u{E7F4}';
    pub const CAMERA: char = '\u{E8B8}';
    pub const MICROPHONE: char = '\u{E720}';
    pub const SOUND: char = '\u{E767}';
    pub const FILM: char = '\u{E8B2}';
    pub const DOWN: char = '\u{E70D}';
    pub const TICK: char = '\u{E73E}';
    pub const WARNING: char = '\u{E7BA}';
    pub const PLAY: char = '\u{E768}';
    pub const PLAY_SOLID: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{E769}';
    pub const RECYCLE: char = '\u{E74D}';
}

impl Ui<'_> {
    fn press(&mut self, r: Rect, id: Id) {
        self.places.push((r, id));
    }

    fn draw(&self, f: impl FnOnce(&Canvas, &Theme)) {
        if let Some(canvas) = self.canvas {
            f(canvas, self.theme);
        }
    }

    fn ring(&self, r: Rect, radius: f32, id: Id) {
        if self.touch.focus == Some(id) {
            self.draw(|c, t| c.outline(r.inset(-3.0), radius + 3.0, t.text, 2.0));
        }
    }

    fn is_over(&self, id: Id) -> bool {
        self.touch.over == Some(id)
    }

    fn is_down(&self, id: Id) -> bool {
        self.is_over(id) && self.touch.down == Some(id)
    }

    /// A button with words. Returns its left side.
    fn button(&mut self, right: f32, middle: f32, text: &str, id: Id, strong: bool) -> f32 {
        let w = self.graphics.measure(text, BODY, None).0 + 24.0;
        let r = Rect::new(right - w, middle - 16.0, w, 32.0);
        let (over, down) = (self.is_over(id), self.is_down(id));
        self.draw(|c, t| {
            if strong {
                c.fill(r, 5.0, t.accent);
                let shade = if down { 0.16 } else if over { 0.08 } else { 0.0 };
                c.fill(r, 5.0, Colour { a: shade, ..t.back });
                c.text(r, text, BODY, t.on_accent, Align::Middle);
            } else {
                c.fill(r, 5.0, if over && !down { t.control_hover } else { t.control });
                c.outline(r, 5.0, t.control_edge, 1.0);
                c.text(r, text, BODY, if down { t.quiet } else { t.text }, Align::Middle);
            }
        });
        self.ring(r, 5.0, id);
        self.press(r, id);
        r.x
    }

    /// A button that opens a list. It starts at `left` or later, and long names end in dots.
    fn choice(&mut self, left: f32, right: f32, middle: f32, text: &str, id: Id, enabled: bool) {
        let w = (self.graphics.measure(text, BODY, None).0 + 40.0).min(right - left);
        let r = Rect::new(right - w, middle - 15.0, w, 30.0);
        let over = enabled && self.is_over(id);
        self.draw(|c, t| {
            c.fill(r, 5.0, if over { t.control_hover } else { t.control });
            c.outline(r, 5.0, t.control_edge, 1.0);
            let ink = if enabled { t.text } else { Colour { a: 0.6, ..t.quiet } };
            c.text(Rect::new(r.x + 11.0, r.y, r.w - 38.0, r.h), text, BODY, ink, Align::Left);
            c.icon(Rect::new(r.right() - 25.0, r.y, 16.0, r.h), glyph::DOWN, 9.0, if enabled { t.quiet } else { ink });
        });
        if enabled {
            self.ring(r, 5.0, id);
            self.press(r, id);
        }
    }

    /// Takes the place of a list that would be empty.
    fn none(&self, right: f32, middle: f32, text: &str) {
        self.draw(|c, t| c.text(Rect::new(right - 160.0, middle - 11.0, 160.0, 22.0), text, BODY, t.quiet, Align::Right));
    }

    fn switch(&mut self, right: f32, middle: f32, on: bool, id: Id) {
        let r = Rect::new(right - 40.0, middle - 10.0, 40.0, 20.0);
        let over = self.is_over(id);
        self.draw(|c, t| {
            let x = if on { r.right() - 10.0 } else { r.x + 10.0 };
            if on {
                c.fill(r, 10.0, Colour { a: if over { 0.9 } else { 1.0 }, ..t.accent });
                c.dot(x, middle, if over { 7.0 } else { 6.0 }, t.on_accent);
            } else {
                c.fill(r, 10.0, if over { t.control_hover } else { t.control });
                c.outline(r, 10.0, Colour { a: 0.75, ..t.quiet }, 1.0);
                c.dot(x, middle, if over { 7.0 } else { 6.0 }, t.quiet);
            }
        });
        self.ring(r, 10.0, id);
        self.press(r, id);
    }

    /// The name of a row. Returns where there is room again.
    fn label(&self, x: f32, middle: f32, icon: char, text: &str) -> f32 {
        self.draw(|c, t| {
            c.icon(Rect::new(x, middle - 11.0, 22.0, 22.0), icon, 16.0, t.quiet);
            c.text(Rect::new(x + 32.0, middle - 11.0, 180.0, 22.0), text, BODY, t.text, Align::Left);
        });
        x + 32.0 + self.graphics.measure(text, BODY, None).0 + 16.0
    }
}

/// What the main window needs to know.
pub struct Main<'a> {
    pub settings: &'a Settings,
    pub logo: Option<&'a (Vec<u8>, u32)>,
    pub screen: &'a str,
    pub cameras: bool,
    pub camera: &'a str,
    pub camera_blocked: bool,
    pub microphones: bool,
    pub microphone: &'a str,
    pub microphone_blocked: bool,
    pub problem: Option<&'a str>,
    pub saving: bool,
    pub shortcut: bool,
    pub recent: &'a [String],
}

pub const MAIN_WIDTH: f32 = 392.0;

/// Draws the main window and returns its height.
pub fn main(ui: &mut Ui, m: &Main) -> f32 {
    const EDGE: f32 = 18.0;
    let wide = MAIN_WIDTH - 2.0 * EDGE;
    let right = MAIN_WIDTH - EDGE - 14.0;
    let s = m.settings;
    ui.draw(|c, t| {
        c.fill(Rect::new(-1.0, -1.0, MAIN_WIDTH + 2.0, 4000.0), 0.0, t.back);
        if let Some((pixels, side)) = m.logo {
            c.image(Rect::new(EDGE, 8.0, 40.0, 40.0), pixels, *side, *side, 0.0);
        }
        c.text(Rect::new(EDGE + 52.0, 7.0, 280.0, 24.0), "Recoon", font(17.0, 600), t.text, Align::Left);
        c.text(Rect::new(EDGE + 52.0, 29.0, 280.0, 18.0), "Your screen, with you in the corner", SMALL, t.quiet, Align::Left);
    });
    let mut y = 62.0;

    let mut blocked: Vec<(&str, &str, Id)> = Vec::new();
    if m.camera_blocked && s.camera_on {
        blocked.push(("Camera", "Windows blocks the camera. Allow it to be in the corner.", Id::AllowCamera));
    }
    if m.microphone_blocked && s.microphone_on {
        blocked.push(("Microphone", "Windows blocks the microphone. Allow it to record your voice.", Id::AllowMicrophone));
    }
    if !blocked.is_empty() {
        let text_wide = wide - 28.0 - 80.0;
        let heights: Vec<f32> = blocked.iter().map(|b| 20.0 + ui.graphics.measure(b.1, SMALL, Some(text_wide)).1).collect();
        let r = Rect::new(EDGE, y, wide, heights.iter().sum::<f32>() + 12.0 * (heights.len() as f32 + 1.0));
        ui.draw(|c, t| {
            c.fill(r, 8.0, t.warn);
            c.outline(r, 8.0, t.line, 1.0);
        });
        let mut top = y + 12.0;
        for ((name, why, id), h) in blocked.iter().zip(&heights) {
            ui.draw(|c, t| {
                c.text(Rect::new(EDGE + 14.0, top, text_wide, 20.0), name, STRONG, t.text, Align::Left);
                c.paragraph(Rect::new(EDGE + 14.0, top + 20.0, text_wide, h - 20.0), why, SMALL, t.quiet);
            });
            ui.button(right, top + h / 2.0, "Allow", *id, false);
            top += h + 12.0;
        }
        y += r.h + 14.0;
    }

    // The card with one row for each choice.
    const ROW: f32 = 46.0;
    let extra = if s.camera_on && m.cameras { 38.0 } else { 0.0 };
    let card = Rect::new(EDGE, y, wide, ROW * 5.0 + extra);
    ui.draw(|c, t| {
        c.fill(card, 8.0, t.card);
        c.outline(card, 8.0, t.line, 1.0);
        for i in 1..5 {
            let line = card.y + ROW * i as f32 + if i > 1 { extra } else { 0.0 };
            c.fill(Rect::new(card.x + 1.0, line - 0.5, card.w - 2.0, 1.0), 0.0, t.line);
        }
    });
    let left = card.x + 12.0;
    let mut middle = card.y + ROW / 2.0;
    let free = ui.label(left, middle, glyph::SCREEN, "Screen");
    ui.choice(free.max(right - 230.0), right, middle, m.screen, Id::Screen, true);
    middle += ROW;
    let free = ui.label(left, middle, glyph::CAMERA, "Camera");
    if m.cameras {
        ui.choice(free, right - 52.0, middle, m.camera, Id::CameraChoice, s.camera_on);
    } else {
        ui.none(right - 52.0, middle, "None found");
    }
    ui.switch(right, middle, s.camera_on, Id::Camera);
    if extra > 0.0 {
        let line = middle + 35.0;
        ui.draw(|c, t| c.text(Rect::new(left + 32.0, line - 11.0, 40.0, 22.0), "Size", SMALL, t.quiet, Align::Left));
        let all = Rect::new(left + 66.0, line - 13.0, 108.0, 26.0);
        ui.draw(|c, t| {
            c.fill(all, 5.0, t.control);
            c.outline(all, 5.0, t.control_edge, 1.0);
        });
        for (i, size) in Size::ALL.into_iter().enumerate() {
            let r = Rect::new(all.x + 36.0 * i as f32, all.y, 36.0, 26.0);
            let (chosen, over) = (s.size == size, ui.is_over(Id::Size(size)));
            ui.draw(|c, t| {
                if chosen {
                    c.fill(r.inset(3.0), 3.5, t.accent);
                } else if over {
                    c.fill(r.inset(3.0), 3.5, t.control_hover);
                }
                c.text(r, size.letter(), font(12.5, if chosen { 600 } else { 400 }), if chosen { t.on_accent } else { t.text }, Align::Middle);
            });
            ui.ring(r.inset(3.0), 3.5, Id::Size(size));
            ui.press(r, Id::Size(size));
        }
        let words = ui.graphics.measure("Mirror", SMALL, None).0;
        let tick = Rect::new(right - words - 26.0, line - 9.0, 18.0, 18.0);
        ui.draw(|c, t| {
            if s.mirrored {
                c.fill(tick, 4.0, t.accent);
                c.icon(tick, glyph::TICK, 12.0, t.on_accent);
            } else {
                c.fill(tick, 4.0, t.control);
                c.outline(tick, 4.0, Colour { a: 0.75, ..t.quiet }, 1.0);
            }
            c.text(Rect::new(tick.right() + 8.0, line - 11.0, words + 4.0, 22.0), "Mirror", SMALL, t.text, Align::Left);
        });
        ui.ring(tick, 4.0, Id::Mirror);
        ui.press(Rect::new(tick.x - 6.0, line - 14.0, words + 38.0, 28.0), Id::Mirror);
    }
    middle += ROW + extra;
    let free = ui.label(left, middle, glyph::MICROPHONE, "Microphone");
    if m.microphones {
        ui.choice(free, right - 52.0, middle, m.microphone, Id::MicrophoneChoice, s.microphone_on);
    } else {
        ui.none(right - 52.0, middle, "None found");
    }
    ui.switch(right, middle, s.microphone_on, Id::Microphone);
    middle += ROW;
    let _ = ui.label(left, middle, glyph::SOUND, "Computer sound");
    ui.switch(right, middle, s.computer_sound, Id::ComputerSound);
    middle += ROW;
    let free = ui.label(left, middle, glyph::FILM, "Frame rate");
    ui.choice(free, right, middle, if s.fps == 30 { "30 fps" } else { "60 fps" }, Id::FrameRate, true);
    y += card.h + 14.0;

    if let Some(problem) = m.problem {
        let h = ui.graphics.measure(problem, BODY, Some(wide - 30.0)).1;
        ui.draw(|c, t| {
            let red = t.problem();
            c.icon(Rect::new(EDGE + 2.0, y, 20.0, 20.0), glyph::WARNING, 15.0, red);
            c.paragraph(Rect::new(EDGE + 30.0, y, wide - 30.0, h), problem, BODY, red);
        });
        y += h + 14.0;
    }

    let r = Rect::new(EDGE, y, wide, 42.0);
    let (over, down) = (ui.is_over(Id::Record) && !m.saving, ui.is_down(Id::Record));
    let keys = if m.shortcut { "Ctrl+Alt+R" } else { "" };
    let name = if m.saving { "Saving" } else { "Record" };
    let (a, b) = (ui.graphics.measure(name, STRONG, None).0, ui.graphics.measure(keys, SMALL, None).0);
    ui.draw(|c, _| {
        let white = colour(0xFFFFFF, 1.0);
        c.fill(r, 8.0, colour(RED, if m.saving { 0.5 } else { 1.0 }));
        c.fill(r, 8.0, colour(0x000000, if down { 0.14 } else if over { 0.07 } else { 0.0 }));
        let gap = if b > 0.0 { 10.0 } else { 0.0 };
        let x = r.x + (r.w - (20.0 + a + gap + b)) / 2.0;
        c.dot(x + 5.0, r.y + 21.0, 5.0, white);
        c.text(Rect::new(x + 20.0, r.y, a + 4.0, r.h), name, STRONG, white, Align::Left);
        c.text(Rect::new(x + 20.0 + a + gap, r.y + 0.5, b + 4.0, r.h), keys, SMALL, colour(0xFFFFFF, 0.9), Align::Left);
    });
    if !m.saving {
        ui.ring(r, 8.0, Id::Record);
        ui.press(r, Id::Record);
    }
    y += r.h + 16.0;

    if !m.recent.is_empty() {
        let w = ui.graphics.measure("Open folder", SMALL, None).0;
        let link = Rect::new(EDGE + wide - w - 4.0, y, w + 4.0, 20.0);
        let over = ui.is_over(Id::Folder);
        ui.draw(|c, t| {
            c.text(Rect::new(EDGE + 2.0, y, 200.0, 20.0), "Recent", font(12.5, 600), t.quiet, Align::Left);
            let ink = Colour { a: if over { 0.8 } else { 1.0 }, ..t.accent };
            c.text(link, "Open folder", SMALL, ink, Align::Right);
        });
        ui.ring(link, 3.0, Id::Folder);
        ui.press(link, Id::Folder);
        y += 25.0;
        for (i, name) in m.recent.iter().enumerate() {
            let r = Rect::new(EDGE - 4.0, y, wide + 8.0, 28.0);
            let over = ui.is_over(Id::Recent(i));
            ui.draw(|c, t| {
                if over {
                    c.fill(r, 5.0, Colour { a: 0.06, ..t.text });
                }
                c.icon(Rect::new(r.x + 6.0, y, 18.0, 28.0), glyph::PLAY, 12.0, t.quiet);
                c.text(Rect::new(r.x + 32.0, y, r.w - 40.0, 28.0), name, font(13.0, 400), t.text, Align::Left);
            });
            ui.ring(r.inset(2.0), 4.0, Id::Recent(i));
            ui.press(r, Id::Recent(i));
            y += 28.0;
        }
        y += 4.0;
    }
    y + 10.0
}

pub const BAR: (f32, f32) = (226.0, 44.0);

/// The small bar on screen while recording. It is not in the video.
pub fn bar(ui: &mut Ui, seconds: f64, paused: bool, saving: bool) {
    let r = Rect::new(0.0, 0.0, BAR.0, BAR.1);
    ui.draw(|c, t| {
        c.fill(r, 22.0, if t.dark { colour(0x2B2B2B, 0.97) } else { colour(0xFCFCFC, 0.97) });
        c.outline(r, 22.0, if t.dark { colour(0xFFFFFF, 0.16) } else { colour(0x000000, 0.16) }, 1.0);
        c.dot(22.0, 22.0, 4.5, if paused || saving { t.quiet } else { colour(RED, 1.0) });
        let text = if saving { "Saving".into() } else { clock::text(seconds) };
        c.text(Rect::new(35.0, 0.0, 70.0, 43.0), &text, Font { size: 15.0, weight: 600, steady: true }, t.text, Align::Left);
    });
    let red = colour(RED, 1.0);
    for (i, id) in [Id::Pause, Id::Stop, Id::Discard].into_iter().enumerate() {
        let r = Rect::new(BAR.0 - 122.0 + 38.0 * i as f32, 5.0, 34.0, 34.0);
        let (over, down) = (ui.is_over(id), ui.is_down(id));
        ui.draw(|c, t| {
            if !saving && over {
                c.fill(r, 17.0, Colour { a: if down { 0.14 } else { 0.08 }, ..t.text });
            }
            let ink = |c: Colour| Colour { a: if saving { 0.35 } else { 1.0 }, ..c };
            match id {
                Id::Pause => c.icon(r, if paused { glyph::PLAY_SOLID } else { glyph::PAUSE }, 15.0, ink(t.text)),
                Id::Stop => c.fill(r.middle(13.0, 13.0), 2.5, ink(red)),
                _ => c.icon(r, glyph::RECYCLE, 15.0, ink(t.text)),
            }
        });
        if !saving {
            ui.press(r, id);
        }
    }
}

pub const COUNTDOWN: f32 = 180.0;

pub fn countdown(ui: &mut Ui, number: u32) {
    let r = Rect::new(0.0, 0.0, COUNTDOWN, COUNTDOWN);
    ui.draw(|c, _| {
        c.fill(r, COUNTDOWN / 2.0, colour(0x000000, 0.72));
        c.text(Rect { y: -7.0, ..r }, &number.to_string(), font(96.0, 600), colour(0xFFFFFF, 1.0), Align::Middle);
    });
}

/// What the window shows after a recording.
pub struct Finished<'a> {
    pub name: &'a str,
    pub details: &'a str,
    pub warning: bool,
    pub picture: Option<(&'a [u8], u32, u32)>,
    /// The size that the picture has, at 96 dots an inch.
    pub size: (f32, f32),
    pub copied: bool,
}

pub const FINISHED_WIDTH: f32 = 640.0;

/// Draws the window after a recording and returns its height.
pub fn finished(ui: &mut Ui, f: &Finished) -> f32 {
    let area = Rect::new(0.0, 0.0, FINISHED_WIDTH, f.size.1);
    let picture = area.middle(f.size.0, f.size.1);
    let over = ui.is_over(Id::Open);
    ui.draw(|c, t| {
        c.fill(Rect::new(-1.0, -1.0, FINISHED_WIDTH + 2.0, 4000.0), 0.0, t.back);
        c.fill(area, 0.0, colour(0x000000, 1.0));
        if let Some((pixels, w, h)) = f.picture {
            c.image(picture, pixels, w, h, 0.0);
        }
        let play = area.middle(68.0, 68.0);
        c.fill(play, 34.0, colour(0x000000, if over { 0.75 } else { 0.6 }));
        c.icon(Rect { x: play.x + 2.0, ..play }, glyph::PLAY_SOLID, 26.0, colour(0xFFFFFF, 1.0));
    });
    let top = area.h;
    let line = top + 34.0;
    let right = FINISHED_WIDTH - 16.0;
    let mut x = ui.button(right, line, "Open", Id::Open, true) - 8.0;
    x = ui.button(x, line, if f.copied { "Copied" } else { "Copy file" }, Id::Copy, false) - 8.0;
    x = ui.button(x, line, "Show in folder", Id::Show, false) - 8.0;
    let r = Rect::new(x - 34.0, line - 16.0, 34.0, 32.0);
    let over = ui.is_over(Id::Recycle);
    ui.draw(|c, t| {
        c.fill(r, 5.0, if over { t.control_hover } else { t.control });
        c.outline(r, 5.0, t.control_edge, 1.0);
        c.icon(r, glyph::RECYCLE, 15.0, t.text);
        let w = r.x - 28.0;
        c.text(Rect::new(16.0, top + 14.0, w, 20.0), f.name, STRONG, t.text, Align::Left);
        c.text(Rect::new(16.0, top + 35.0, w, 18.0), f.details, SMALL, if f.warning { t.problem() } else { t.quiet }, Align::Left);
    });
    ui.ring(r, 5.0, Id::Recycle);
    ui.press(r, Id::Recycle);
    // The picture opens the video too. It comes last, so that Tab stops at the button first.
    ui.press(area, Id::Open);
    top + 68.0
}
