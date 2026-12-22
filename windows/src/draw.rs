//! Draws the app's own windows with Direct2D. All sizes are in units of 1/96 inch, so the same
//! numbers are sharp at 100% and at 200%.
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

pub type Colour = D2D1_COLOR_F;

/// 0xRRGGBB with an opacity.
pub const fn colour(rgb: u32, a: f32) -> Colour {
    D2D1_COLOR_F {
        r: (rgb >> 16 & 255) as f32 / 255.0,
        g: (rgb >> 8 & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn inset(&self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// A box of this size in the middle.
    pub fn middle(&self, w: f32, h: f32) -> Rect {
        Rect::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }

    fn rounded(&self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT { rect: self.d2d(), radiusX: radius, radiusY: radius }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// Size and weight of a text. The font is always Segoe UI.
#[derive(Clone, Copy)]
pub struct Font {
    pub size: f32,
    pub weight: i32,
    /// Digits of one width, so that a running clock does not shake.
    pub steady: bool,
}

pub const fn font(size: f32, weight: i32) -> Font {
    Font { size, weight, steady: false }
}

/// Everything that windows share.
pub struct Graphics {
    device: ID3D11Device,
    d2d: ID2D1Device,
    factory: IDXGIFactory2,
    composition: IDCompositionDevice,
    write: IDWriteFactory,
    icons: HSTRING,
}

impl Graphics {
    pub fn new() -> Result<Graphics> {
        unsafe {
            let device = crate::gpu::device()?;
            let dxgi: IDXGIDevice = device.cast()?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // Windows 11 has the first, Windows 10 the second. Both hold the same symbols.
            let mut fonts = None;
            write.GetSystemFontCollection(&mut fonts, false)?;
            let (mut index, mut found) = (0, Default::default());
            fonts.unwrap().FindFamilyName(w!("Segoe Fluent Icons"), &mut index, &mut found)?;
            Ok(Graphics {
                d2d: D2D1CreateDevice(&dxgi, None)?,
                factory: dxgi.GetAdapter()?.GetParent()?,
                composition: DCompositionCreateDevice(&dxgi)?,
                write,
                icons: if found.as_bool() { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }.into(),
                device,
            })
        }
    }

    fn canvas(&self, context: &ID2D1DeviceContext, scale: f32) -> Result<Canvas<'_>> {
        unsafe {
            context.SetDpi(96.0 * scale, 96.0 * scale);
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = context.CreateSolidColorBrush(&colour(0, 1.0), None)?;
            Ok(Canvas { graphics: self, context: context.clone(), brush, scale })
        }
    }

    /// Draws without a window and returns the pixels (blue, green, red, alpha).
    pub fn picture(&self, width: u32, height: u32, scale: f32, draw: impl FnOnce(&Canvas)) -> Result<Vec<u8>> {
        unsafe {
            let context = self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let bitmap = |options| context.CreateBitmap(
                D2D_SIZE_U { width, height }, None, 0,
                &D2D1_BITMAP_PROPERTIES1 { bitmapOptions: options, ..properties(96.0 * scale) },
            );
            let target = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
            let copy = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            context.SetTarget(&target);
            context.BeginDraw();
            context.Clear(None);
            draw(&self.canvas(&context, scale)?);
            context.EndDraw(None, None)?;
            copy.CopyFromBitmap(None, &target, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height as usize {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), width as usize * 4));
            }
            copy.Unmap()?;
            Ok(out)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout(&self, text: &str, font: Font, family: &HSTRING, w: f32, h: f32, align: Align, wrap: bool) -> Result<IDWriteTextLayout> {
        unsafe {
            let format = self.write.CreateTextFormat(family, None, DWRITE_FONT_WEIGHT(font.weight), DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL, font.size, w!("en-us"))?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let text: Vec<u16> = text.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(&text, &format, w, h)?;
            if wrap {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            } else {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let dots = self.write.CreateEllipsisTrimmingSign(&format)?;
                layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            }
            if font.steady {
                let features = self.write.CreateTypography()?;
                features.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
                layout.SetTypography(&features, DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
            }
            Ok(layout)
        }
    }

    /// Width and height of a text. With `wrap`, inside that width.
    pub fn measure(&self, text: &str, font: Font, wrap: Option<f32>) -> (f32, f32) {
        let find = || unsafe {
            let layout = self.layout(text, font, &"Segoe UI".into(), wrap.unwrap_or(4000.0), 4000.0, Align::Left, wrap.is_some())?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok::<_, windows::core::Error>((m.width.ceil(), m.height.ceil()))
        };
        find().unwrap_or((0.0, 0.0))
    }
}

fn properties(dpi: f32) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: dpi,
        dpiY: dpi,
        ..Default::default()
    }
}

/// What a window shows. It can be see-through.
pub struct Surface {
    chain: IDXGISwapChain1,
    context: ID2D1DeviceContext,
    size: (u32, u32),
    _target: IDCompositionTarget,
}

impl Surface {
    pub fn new(graphics: &Graphics, window: HWND, width: u32, height: u32) -> Result<Surface> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let chain = graphics.factory.CreateSwapChainForComposition(&graphics.device, &desc, None)?;
            let target = graphics.composition.CreateTargetForHwnd(window, true)?;
            let visual = graphics.composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            graphics.composition.Commit()?;
            let context = graphics.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            Ok(Surface { chain, context, size: (width, height), _target: target })
        }
    }

    pub fn paint(&mut self, graphics: &Graphics, width: u32, height: u32, scale: f32, draw: impl FnOnce(&Canvas)) -> Result<()> {
        unsafe {
            if self.size != (width, height) {
                self.chain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = (width, height);
            }
            let buffer: IDXGISurface = self.chain.GetBuffer(0)?;
            let target = self.context.CreateBitmapFromDxgiSurface(&buffer, Some(&D2D1_BITMAP_PROPERTIES1 {
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..properties(96.0 * scale)
            }))?;
            self.context.SetTarget(&target);
            self.context.BeginDraw();
            self.context.Clear(None);
            draw(&graphics.canvas(&self.context, scale)?);
            let drawn = self.context.EndDraw(None, None);
            // Nothing may hold the buffer when the window changes its size.
            self.context.SetTarget(None);
            drawn?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

pub struct Canvas<'a> {
    graphics: &'a Graphics,
    context: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    pub scale: f32,
}

impl Canvas<'_> {
    fn with(&self, c: Colour) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Colour) {
        unsafe { self.context.FillRoundedRectangle(&r.rounded(radius), self.with(c)) };
    }

    /// A line inside the edge of `r`, one unit wide.
    pub fn outline(&self, r: Rect, radius: f32, c: Colour, width: f32) {
        unsafe { self.context.DrawRoundedRectangle(&r.inset(width / 2.0).rounded(radius - width / 2.0), self.with(c), width, None) };
    }

    pub fn dot(&self, x: f32, y: f32, radius: f32, c: Colour) {
        self.fill(Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0), radius, c);
    }

    /// One line in the middle of the height of `r`. What does not fit ends in dots.
    pub fn text(&self, r: Rect, text: &str, font: Font, c: Colour, align: Align) {
        self.write(r, text, font, &"Segoe UI".into(), c, align, false);
    }

    /// As many lines as it takes, from the top of `r`.
    pub fn paragraph(&self, r: Rect, text: &str, font: Font, c: Colour) {
        self.write(r, text, font, &"Segoe UI".into(), c, Align::Left, true);
    }

    /// A symbol in the middle of `r`.
    pub fn icon(&self, r: Rect, glyph: char, size: f32, c: Colour) {
        self.write(r, glyph.encode_utf8(&mut [0; 4]), font(size, 400), &self.graphics.icons, c, Align::Middle, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn write(&self, r: Rect, text: &str, font: Font, family: &HSTRING, c: Colour, align: Align, wrap: bool) {
        if let Ok(layout) = self.graphics.layout(text, font, family, r.w, r.h, align, wrap) {
            let snap = |v: f32| (v * self.scale).round() / self.scale;
            unsafe {
                self.context.DrawTextLayout(Vector2 { X: snap(r.x), Y: snap(r.y) }, &layout, self.with(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }

    /// Pixels (blue, green, red, alpha) stretched over `r`, with round corners.
    pub fn image(&self, r: Rect, pixels: &[u8], width: u32, height: u32, radius: f32) {
        // On whole pixels, so that a picture made for this size stays as sharp as it is.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let r = Rect::new(snap(r.x), snap(r.y), snap(r.w), snap(r.h));
        let draw = || unsafe {
            let bitmap = self.context.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &properties(96.0))?;
            let brush = self.context.CreateBitmapBrush(&bitmap, None, None)?;
            brush.SetTransform(&Matrix3x2 { M11: r.w / width as f32, M12: 0.0, M21: 0.0, M22: r.h / height as f32, M31: r.x, M32: r.y });
            self.context.FillRoundedRectangle(&r.rounded(radius), &brush);
            Ok::<_, windows::core::Error>(())
        };
        let _ = draw();
    }
}
