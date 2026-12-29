//! Draws the animated modes with Direct3D 11: one shader, one swap chain per monitor.

use crate::{
    log,
    saver::Cover,
    settings::{Mode, Settings},
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        Globalization::*,
        Graphics::{
            Direct3D::{Fxc::D3DCompile, *},
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        Media::MediaFoundation::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            SystemInformation::GetLocalTime,
        },
    },
    core::*,
};

const SHADER: &str = include_str!("shader.hlsl");
const HINT: &str = "OLED Guard is protecting your screen  \u{b7}  move the mouse or press a key to return";
const HINT_SECONDS: f32 = 3.5;
const HINT_FADE: f32 = 1.2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    size: [f32; 2],
    time: f32,
    mode: i32,
    brightness: f32,
    seed: f32,
    cover: [f32; 2],
    text_rect: [f32; 4],
    text_color: [f32; 4],
    pill: f32,
    unused: [f32; 3],
}

struct Target {
    swap: IDXGISwapChain1,
    view: ID3D11RenderTargetView,
    w: f32,
    h: f32,
    primary: bool,
}

struct Text {
    view: ID3D11ShaderResourceView,
    w: f32,
    h: f32,
}

pub struct Renderer {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    constants: ID3D11Buffer,
    targets: Vec<Target>,
    mode: Mode,
    brightness: f32,
    seed: f32,
    start: Instant,
    scale: f32,
    hint: Option<Text>,
    clock: Option<Text>,
    clock_shows: String,
    video: Option<Video>,
}

impl Renderer {
    pub fn new(s: &Settings, covers: &[Cover]) -> Result<Self> {
        unsafe {
            let (mut device, mut ctx) = (None, None);
            let base = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            // Video decoding needs a flag that not every driver has.
            for flags in [base | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, base] {
                let made = D3D11CreateDevice(
                    None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION,
                    Some(&mut device), None, Some(&mut ctx),
                );
                if made.is_ok() {
                    break;
                }
            }
            let device: ID3D11Device = device.ok_or_else(|| Error::from(E_FAIL))?;
            let ctx: ID3D11DeviceContext = ctx.ok_or_else(|| Error::from(E_FAIL))?;

            let (vs_code, ps_code) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("ps"), s!("ps_5_0"))?);
            let (mut vs, mut ps, mut constants, mut sampler) = (None, None, None, None);
            device.CreateVertexShader(bytes(&vs_code), None, Some(&mut vs))?;
            device.CreatePixelShader(bytes(&ps_code), None, Some(&mut ps))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Frame>() as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(vs.as_ref(), None);
            ctx.PSSetShader(ps.as_ref(), None);
            ctx.PSSetConstantBuffers(0, Some(&[constants.clone()]));
            ctx.PSSetSamplers(0, Some(&[sampler]));

            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let targets = covers.iter().map(|c| target(&device, &factory, c)).collect::<Result<Vec<_>>>()?;
            let height = targets.iter().find(|t| t.primary).or(targets.first()).map_or(1080.0, |t| t.h);
            let scale = (height / 1080.0).max(0.75);

            let mut r = Self {
                hint: text(&device, &[(HINT, w!("Segoe UI"), 19.0 * scale)]).ok(),
                device,
                ctx,
                constants: constants.unwrap(),
                targets,
                mode: s.mode,
                brightness: s.brightness as f32,
                seed: (std::time::UNIX_EPOCH.elapsed().unwrap_or_default().subsec_micros() % 1000) as f32 / 1000.0,
                start: Instant::now(),
                scale,
                clock: None,
                clock_shows: String::new(),
                video: None,
            };
            if s.mode == Mode::Video {
                let path = s.video_path.as_deref().unwrap_or_default();
                if Path::new(path).is_file() {
                    r.video = Video::open(&r.device, path).inspect_err(|e| log!("video failed: {e}")).ok();
                }
                if r.video.is_none() {
                    log!("no playable video, showing Aurora");
                    r.mode = Mode::Aurora;
                }
            }
            r.draw()?;
            Ok(r)
        }
    }

    pub fn draw(&mut self) -> Result<()> {
        let t = self.start.elapsed().as_secs_f32();
        if self.mode == Mode::Blackout {
            self.update_clock();
        }
        if let Some(v) = &mut self.video {
            if v.failed() {
                log!("the video can't be played, showing Aurora");
                self.video = None;
                self.mode = Mode::Aurora;
            } else {
                v.update(&self.device);
            }
        }
        let hint_alpha = (1.0 - (t - HINT_SECONDS) / HINT_FADE).clamp(0.0, 1.0);

        for target in &self.targets {
            let mut f = Frame {
                size: [target.w, target.h],
                time: t,
                brightness: self.brightness,
                seed: self.seed,
                cover: [1.0; 2],
                mode: match self.mode {
                    Mode::Aurora => 0,
                    Mode::Spectrum => 1,
                    Mode::Video => 3, // black until the first frame arrives
                    Mode::Blackout | Mode::ScreenOff => 3,
                },
                ..Default::default()
            };
            let mut video_view = None;
            if let Some((view, w, h)) = self.video.as_ref().and_then(|v| v.frame.as_ref()) {
                f.mode = 2;
                video_view = Some(view.clone());
                let (video, window) = (w / h, target.w / target.h);
                f.cover = if video > window { [window / video, 1.0] } else { [1.0, video / window] };
            }
            let mut text_view = None;
            if let (Mode::Blackout, Some(c)) = (self.mode, &self.clock) {
                // Drifts and bounces, so no lit pixel stays in one place.
                let x = bounce(t * 28.0 * self.scale + self.seed * 900.0, target.w - c.w);
                let y = bounce(t * 19.0 * self.scale + self.seed * 500.0, target.h - c.h);
                let [r, g, b] = hsv(t * 6.0 / 360.0, 0.35, 0.42 * (0.4 + 0.6 * self.brightness));
                f.text_rect = [x, y, c.w, c.h];
                f.text_color = [r, g, b, 1.0];
                text_view = Some(c.view.clone());
            }
            if let (true, true, Some(h)) = (target.primary, hint_alpha > 0.0 && text_view.is_none(), &self.hint) {
                f.text_rect = [((target.w - h.w) / 2.0).round(), (target.h - h.h - 60.0 * self.scale).round(), h.w, h.h];
                f.text_color = [0.93, 0.945, 0.97, 0.86 * hint_alpha];
                f.pill = 0.6 * hint_alpha;
                text_view = Some(h.view.clone());
            }
            unsafe {
                self.ctx.UpdateSubresource(&self.constants, 0, None, (&raw const f).cast(), 0, 0);
                self.ctx.PSSetShaderResources(0, Some(&[text_view, video_view]));
                self.ctx.OMSetRenderTargets(Some(&[Some(target.view.clone())]), None);
                self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    Width: target.w, Height: target.h, MaxDepth: 1.0, ..Default::default()
                }]));
                self.ctx.Draw(3, 0);
                target.swap.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        // The video texture is written to between frames, so it must not stay bound.
        unsafe { self.ctx.PSSetShaderResources(0, Some(&[None, None])) };
        Ok(())
    }

    fn update_clock(&mut self) {
        let (time, date) = now_text();
        let shows = format!("{time}|{date}");
        if shows != self.clock_shows {
            let lines = [(time.as_str(), w!("Segoe UI Light"), 128.0 * self.scale), (&date, w!("Segoe UI"), 28.0 * self.scale)];
            self.clock = text(&self.device, &lines).ok();
            self.clock_shows = shows;
        }
    }
}

unsafe fn target(device: &ID3D11Device, factory: &IDXGIFactory2, c: &Cover) -> Result<Target> {
    let (w, h) = (c.rect.right - c.rect.left, c.rect.bottom - c.rect.top);
    unsafe {
        let swap = factory.CreateSwapChainForHwnd(
            device,
            c.hwnd,
            &DXGI_SWAP_CHAIN_DESC1 {
                Width: w as u32,
                Height: h as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            },
            None,
            None,
        )?;
        let back: ID3D11Texture2D = swap.GetBuffer(0)?;
        let mut view = None;
        device.CreateRenderTargetView(&back, None, Some(&mut view))?;
        Ok(Target { swap, view: view.unwrap(), w: w as f32, h: h as f32, primary: c.primary })
    }
}

fn compile(entry: PCSTR, model: PCSTR) -> Result<ID3DBlob> {
    let (mut code, mut errors) = (None, None);
    unsafe {
        let r = D3DCompile(
            SHADER.as_ptr().cast(), SHADER.len(), None, None, None, entry, model, 0, 0, &mut code, Some(&mut errors),
        );
        if let (Err(_), Some(e)) = (&r, &errors) {
            log!("shader: {}", String::from_utf8_lossy(bytes(e)));
        }
        r?;
    }
    code.ok_or_else(|| E_FAIL.into())
}

fn bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast(), b.GetBufferSize()) }
}

fn bounce(d: f32, range: f32) -> f32 {
    if range <= 0.0 {
        return 0.0;
    }
    let p = d % (2.0 * range);
    if p > range { 2.0 * range - p } else { p }
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    [0.0, 2.0 / 3.0, 1.0 / 3.0].map(|o| v * (1.0 + s * ((((h + o).fract() * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0) - 1.0)))
}

/// The current time and date in the user's own format.
fn now_text() -> (String, String) {
    let trim = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
    unsafe {
        let now = GetLocalTime();
        let (mut t, mut d) = ([0u16; 64], [0u16; 128]);
        let tn = GetTimeFormatEx(None, TIME_NOSECONDS, Some(&now), None, Some(&mut t));
        let dn = GetDateFormatEx(None, ENUM_DATE_FORMATS_FLAGS(0), Some(&now), w!("dddd, d MMMM"), Some(&mut d), None);
        (trim(&t, tn), trim(&d, dn))
    }
}

/// Draws lines of text into a texture that holds how much each pixel is covered.
fn text(device: &ID3D11Device, lines: &[(&str, PCWSTR, f32)]) -> Result<Text> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut fonts = Vec::new();
        let (mut w, mut h) = (0, 0);
        let mut placed = Vec::new();
        for (line, face, size) in lines {
            let font = CreateFontW(
                -size.round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY, 0, *face,
            );
            SelectObject(dc, font.into());
            let chars: Vec<u16> = line.encode_utf16().collect();
            let mut s = SIZE::default();
            _ = GetTextExtentPoint32W(dc, &chars, &mut s);
            placed.push((chars, font, h));
            fonts.push(font);
            w = w.max(s.cx + 8);
            h += s.cy;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let result = made.and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            SetTextColor(dc, COLORREF(0xFFFFFF));
            SetBkMode(dc, TRANSPARENT);
            for (chars, font, y) in &placed {
                SelectObject(dc, (*font).into());
                _ = TextOutW(dc, 4, *y, chars);
            }
            _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (w * h) as usize);
            let coverage: Vec<u8> = pixels.iter().map(|p| p[1]).collect();
            SelectObject(dc, old);
            _ = DeleteObject(bitmap.into());
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: coverage.as_ptr().cast(), SysMemPitch: w as u32, ..Default::default() };
            let (mut texture, mut view) = (None, None);
            device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            device.CreateShaderResourceView(texture.as_ref().unwrap(), None, Some(&mut view))?;
            Ok(Text { view: view.unwrap(), w: w as f32, h: h as f32 })
        });
        _ = DeleteDC(dc);
        for f in fonts {
            _ = DeleteObject(f.into());
        }
        result
    }
}

// -------------------------------------------------------------------- video

/// Plays the user's clip, muted and looping, into a texture.
struct Video {
    engine: IMFMediaEngine,
    texture: Option<ID3D11Texture2D>,
    /// The picture to draw, once there is one, with its width and height.
    frame: Option<(ID3D11ShaderResourceView, f32, f32)>,
    error: Arc<AtomicBool>,
    _manager: IMFDXGIDeviceManager,
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<AtomicBool>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, p1: usize, p2: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            log!("video error {p1} 0x{p2:08X}");
            self.0.store(true, Relaxed);
        }
        Ok(())
    }
}

impl Video {
    fn open(device: &ID3D11Device, path: &str) -> Result<Self> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(device, token)?;

            let error = Arc::new(AtomicBool::new(false));
            let notify: IMFMediaEngineNotify = Notify(error.clone()).into();
            let mut a = None;
            MFCreateAttributes(&mut a, 3)?;
            let a = a.unwrap();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = factory.CreateInstance(0, &a)?;
            engine.SetMuted(true)?;
            engine.SetLoop(true)?;
            engine.SetSource(&BSTR::from(path))?;
            engine.Play()?;
            Ok(Self { engine, texture: None, frame: None, error, _manager: manager })
        }
    }

    fn failed(&self) -> bool {
        self.error.load(Relaxed)
    }

    fn update(&mut self, device: &ID3D11Device) {
        unsafe {
            if self.engine.OnVideoStreamTick().is_err() {
                return; // no new picture
            }
            let (mut w, mut h) = (0, 0);
            if self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_err() || w == 0 || h == 0 {
                return;
            }
            if self.texture.is_none() {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    ..Default::default()
                };
                if let Err(e) = device.CreateTexture2D(&desc, None, Some(&mut self.texture)) {
                    log!("video texture: {e}");
                    self.error.store(true, Relaxed);
                    return;
                }
            }
            let texture = self.texture.as_ref().unwrap();
            let all = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            if self.engine.TransferVideoFrame(texture, None, &all, None).is_ok() && self.frame.is_none() {
                let mut view = None;
                if device.CreateShaderResourceView(texture, None, Some(&mut view)).is_ok() {
                    self.frame = view.map(|v| (v, w as f32, h as f32));
                }
            }
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        unsafe {
            _ = self.engine.Shutdown();
            _ = MFShutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_compile() {
        assert!(compile(s!("vs"), s!("vs_5_0")).is_ok());
        assert!(compile(s!("ps"), s!("ps_5_0")).is_ok());
    }

    #[test]
    fn bounce_stays_in_range() {
        for i in 0..5000 {
            assert!((0.0..=300.0).contains(&bounce(i as f32 * 1.7, 300.0)));
        }
        assert_eq!(bounce(10.0, -5.0), 0.0);
    }
}
