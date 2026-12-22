//! Turns the captured screen into the encoder's format (NV12, BT.709) on the graphics card, or on
//! the processor when there is no card.
use std::collections::VecDeque;
use std::time::Duration;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_WAS_STILL_DRAWING, IDXGIDevice};
use windows::core::{Interface, PCSTR, Result, s};

/// Studio range BT.709. Colour is taken between the two columns that share it, where H.264 puts it.
const SHADER: &str = r"
Texture2D screen : register(t0);
SamplerState smooth : register(s0);
struct P { float4 at : SV_Position; float2 uv : TEXCOORD0; };
static const float3 weight = float3(0.2126, 0.7152, 0.0722);

P corners(uint i : SV_VertexID) {
    P p;
    p.uv = float2((i << 1) & 2, i & 2);
    p.at = float4(p.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return p;
}
float light(P p) : SV_Target {
    return (16 + 219 * dot(screen.Sample(smooth, p.uv).rgb, weight)) / 255;
}
float2 colour(P p) : SV_Target {
    float2 left = p.uv - float2(0.5 * ddx(p.uv.x), 0);
    float3 c = (screen.Sample(smooth, p.uv).rgb + screen.Sample(smooth, left).rgb) / 2;
    float y = dot(c, weight);
    return (128 + 224 * float2((c.b - y) / 1.8556, (c.r - y) / 1.5748)) / 255;
}
";

/// A Direct3D device on the graphics card, or Windows' own software device without one.
pub fn device() -> Result<ID3D11Device> {
    let mut last = windows::core::Error::empty();
    for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let made = unsafe {
            D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                D3D11_SDK_VERSION, Some(&mut device), None, None)
        };
        match (made, device) {
            (Ok(()), Some(device)) => return Ok(device),
            (Err(e), _) => last = e,
            _ => {}
        }
    }
    Err(last)
}

/// The name of the graphics card that a device runs on.
pub fn name(device: &ID3D11Device) -> String {
    let describe = || unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc() };
    describe().map_or("unknown".into(), |d| {
        String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string()
    })
}

struct Target {
    texture: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
}

/// A picture on its way back from the graphics card.
struct Pending {
    light: ID3D11Texture2D,
    colour: ID3D11Texture2D,
    time: u64,
}

struct Latest {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub struct Converter {
    pub device: ID3D11Device,
    context: ID3D11DeviceContext,
    width: u32,
    height: u32,
    corners: ID3D11VertexShader,
    light: ID3D11PixelShader,
    colour: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    light_target: Target,
    colour_target: Target,
    latest: Option<Latest>,
    pending: VecDeque<Pending>,
    free: Vec<(ID3D11Texture2D, ID3D11Texture2D)>,
}

/// How many pictures may be on their way at once.
const DEPTH: usize = 3;

impl Converter {
    /// `width` and `height` are the video's, and even.
    pub fn new(width: u32, height: u32) -> Result<Converter> {
        let device = device()?;
        unsafe {
            let context = device.GetImmediateContext()?;
            // The capture uses this device from its own threads.
            let _ = context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);

            let vs = compile(s!("corners"), s!("vs_4_0"))?;
            let (mut corners, mut light, mut colour, mut sampler) = (None, None, None, None);
            device.CreateVertexShader(&vs, None, Some(&mut corners))?;
            device.CreatePixelShader(&compile(s!("light"), s!("ps_4_0"))?, None, Some(&mut light))?;
            device.CreatePixelShader(&compile(s!("colour"), s!("ps_4_0"))?, None, Some(&mut colour))?;
            device.CreateSamplerState(&D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..Default::default()
            }, Some(&mut sampler))?;

            let light_target = target(&device, width, height, DXGI_FORMAT_R8_UNORM)?;
            let colour_target = target(&device, width / 2, height / 2, DXGI_FORMAT_R8G8_UNORM)?;
            let mut free = Vec::new();
            for _ in 0..DEPTH {
                free.push((readable(&device, width, height, DXGI_FORMAT_R8_UNORM)?,
                           readable(&device, width / 2, height / 2, DXGI_FORMAT_R8G8_UNORM)?));
            }
            Ok(Converter {
                context, width, height, light_target, colour_target, free,
                corners: corners.unwrap(), light: light.unwrap(), colour: colour.unwrap(), sampler: sampler.unwrap(),
                latest: None, pending: VecDeque::new(), device,
            })
        }
    }

    /// Keeps a copy of the newest screen, so that it can be held and shown again.
    pub fn keep(&mut self, frame: &ID3D11Texture2D, size: (u32, u32)) -> Result<()> {
        if self.latest.as_ref().is_none_or(|l| l.size != size) {
            let (texture, view) = unsafe {
                let mut texture = None;
                self.device.CreateTexture2D(&describe(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE),
                    None, Some(&mut texture))?;
                let texture = texture.unwrap();
                let mut view = None;
                self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
                (texture, view.unwrap())
            };
            self.latest = Some(Latest { texture, view, size });
        }
        let latest = self.latest.as_ref().unwrap();
        // While the screen changes size, a frame can be smaller than what it says it shows.
        let mut real = D3D11_TEXTURE2D_DESC::default();
        unsafe { frame.GetDesc(&mut real) };
        let part = D3D11_BOX { left: 0, top: 0, front: 0, right: size.0.min(real.Width), bottom: size.1.min(real.Height), back: 1 };
        unsafe { self.context.CopySubresourceRegion(&latest.texture, 0, 0, 0, 0, frame, 0, Some(&part)) };
        Ok(())
    }

    pub fn has_picture(&self) -> bool {
        self.latest.is_some()
    }

    pub fn is_full(&self) -> bool {
        self.free.is_empty()
    }

    pub fn is_idle(&self) -> bool {
        self.pending.is_empty()
    }

    /// Starts converting the newest screen, for `time` in the video. Needs a free place.
    pub fn submit(&mut self, time: u64) {
        let (Some(latest), Some((light, colour))) = (&self.latest, self.free.pop()) else { return };
        let (w, h) = (self.width as f32, self.height as f32);
        let (sw, sh) = (latest.size.0 as f32, latest.size.1 as f32);
        // The screen's own pixels, unless the video is smaller or the screen changed its size.
        let same = latest.size.0 / 2 * 2 == self.width && latest.size.1 / 2 * 2 == self.height;
        let scale = if same { 1.0 } else { (w / sw).min(h / sh) };
        let (vw, vh) = (sw * scale, sh * scale);
        let (x, y) = if same { (0.0, 0.0) } else { (((w - vw) / 4.0).floor() * 2.0, ((h - vh) / 4.0).floor() * 2.0) };
        unsafe {
            let c = &self.context;
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.corners, None);
            c.PSSetShaderResources(0, Some(&[Some(latest.view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            for (target, shader, part, black) in [
                (&self.light_target, &self.light, 1.0, [16.0 / 255.0, 0.0, 0.0, 0.0]),
                (&self.colour_target, &self.colour, 0.5, [128.0 / 255.0, 128.0 / 255.0, 0.0, 0.0]),
            ] {
                c.OMSetRenderTargets(Some(&[Some(target.view.clone())]), None);
                if !same {
                    c.ClearRenderTargetView(&target.view, &black);
                }
                c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: x * part, TopLeftY: y * part, Width: vw * part, Height: vh * part, MinDepth: 0.0, MaxDepth: 1.0,
                }]));
                c.PSSetShader(shader, None);
                c.Draw(3, 0);
            }
            c.OMSetRenderTargets(None, None);
            c.CopyResource(&light, &self.light_target.texture);
            c.CopyResource(&colour, &self.colour_target.texture);
            c.Flush();
        }
        self.pending.push_back(Pending { light, colour, time });
    }

    /// Gives the oldest converted picture to `write` as one block of NV12, when it is ready.
    /// Returns false when there is none yet.
    pub fn collect(&mut self, wait: bool, write: impl FnOnce(u64, &mut dyn FnMut(&mut [u8])) -> Result<()>) -> Result<bool> {
        let Some(front) = self.pending.front() else { return Ok(false) };
        let flags = if wait { 0 } else { D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32 };
        let mut light = D3D11_MAPPED_SUBRESOURCE::default();
        let mut colour = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            // The light is drawn first, so once the colour is ready, both are.
            match self.context.Map(&front.colour, 0, D3D11_MAP_READ, flags, Some(&mut colour)) {
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(false),
                other => other?,
            }
            if let Err(e) = self.context.Map(&front.light, 0, D3D11_MAP_READ, 0, Some(&mut light)) {
                self.context.Unmap(&front.colour, 0);
                return Err(e);
            }
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let mut fill = |out: &mut [u8]| {
            let (top, bottom) = out[..w * h * 3 / 2].split_at_mut(w * h);
            for (plane, rows) in [(&light, top), (&colour, bottom)] {
                for (i, row) in rows.chunks_exact_mut(w).enumerate() {
                    // Safety: the driver mapped at least RowPitch bytes for each of the plane's rows.
                    let source = unsafe {
                        std::slice::from_raw_parts((plane.pData as *const u8).add(i * plane.RowPitch as usize), w)
                    };
                    row.copy_from_slice(source);
                }
            }
        };
        let written = write(front.time, &mut fill);
        let done = self.pending.pop_front().unwrap();
        unsafe {
            self.context.Unmap(&done.light, 0);
            self.context.Unmap(&done.colour, 0);
        }
        self.free.push((done.light, done.colour));
        written.map(|()| true)
    }

    /// How long to wait before asking again for a picture that is on its way.
    pub const SOON: Duration = Duration::from_millis(2);
}

fn compile(entry: PCSTR, model: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut errors) = (None, None);
    unsafe {
        let made = D3DCompile(SHADER.as_ptr().cast(), SHADER.len(), None, None, None, entry, model, 0, 0, &mut code, Some(&mut errors));
        if let (Err(e), Some(text)) = (&made, &errors) {
            let text = std::slice::from_raw_parts(text.GetBufferPointer() as *const u8, text.GetBufferSize());
            return Err(windows::core::Error::new(e.code(), String::from_utf8_lossy(text)));
        }
        made?;
        let code = code.unwrap();
        Ok(std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()).to_vec())
    }
}

fn describe(width: u32, height: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

fn target(device: &ID3D11Device, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Target> {
    let (mut texture, mut view) = (None, None);
    unsafe {
        device.CreateTexture2D(&describe(width, height, format, D3D11_BIND_RENDER_TARGET), None, Some(&mut texture))?;
        let texture = texture.unwrap();
        device.CreateRenderTargetView(&texture, None, Some(&mut view))?;
        Ok(Target { texture, view: view.unwrap() })
    }
}

/// A texture that the processor can read.
fn readable(device: &ID3D11Device, width: u32, height: u32, format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    let desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..describe(width, height, format, D3D11_BIND_SHADER_RESOURCE)
    };
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    Ok(texture.unwrap())
}
