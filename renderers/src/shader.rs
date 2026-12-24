//! Worker-owned D3D11 pass and lazily allocated presentation target.
use super::Result;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};
use tracing::info;
use wallengine_core::{
    layout::Rect,
    shader::{Inputs, Playback, extent},
    video::Renderer,
};
use windows::Win32::{
    Foundation::*,
    Graphics::{
        Direct3D::*,
        Direct3D11::*,
        Dxgi::{Common::*, *},
    },
    UI::WindowsAndMessaging::*,
};

const VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vertex.cso"));
const PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/aurora.cso"));
static LIVE: AtomicUsize = AtomicUsize::new(0);
pub fn live_targets() -> usize {
    LIVE.load(Ordering::Relaxed)
}

pub struct Source {
    pub parent: isize,
    pub bounds: Rect,
    pub scale: f32,
    pub cache: Option<(std::path::PathBuf, usize)>,
}

struct Pass<'a> {
    pixel: &'a [u8],
    cache: Option<(&'a std::path::Path, usize)>,
    colors: [Option<[u8; 4]>; 4],
}
const AURORA: Pass = Pass {
    pixel: PS,
    cache: None,
    colors: [
        Some([5, 10, 28, 255]),
        Some([54, 240, 187, 255]),
        Some([79, 108, 252, 255]),
        Some([255, 132, 159, 255]),
    ],
};

struct Target {
    chain: IDXGISwapChain1,
    view: Option<ID3D11RenderTargetView>,
    size: [u32; 2],
}
impl Drop for Target {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}
struct Pipeline {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    constants: ID3D11Buffer,
    factory: IDXGIFactory2,
}
fn display_adapter(factory: &IDXGIFactory2, bounds: Rect) -> Result<IDXGIAdapter1> {
    // SAFETY: enumerated interfaces stay owned through each descriptor query.
    unsafe {
        for i in 0.. {
            let adapter = factory.EnumAdapters1(i)?;
            for j in 0.. {
                let output = match adapter.EnumOutputs(j) {
                    Ok(o) => o,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e.into()),
                };
                let desc = output.GetDesc()?;
                let r = desc.DesktopCoordinates;
                if desc.AttachedToDesktop.as_bool() && (r.left, r.top) == (bounds.x, bounds.y) {
                    return Ok(adapter);
                }
            }
        }
    }
    Err("display adapter missing".into())
}

impl Pipeline {
    fn load(source: &Source) -> Result<Self> {
        let Some((dir, count)) = &source.cache else {
            return Self::new(source.bounds, &AURORA);
        };
        let code = wallengine_core::project::bounded(&dir.join("main.cso"), 4 * 1024 * 1024)?;
        if !code.starts_with(b"DXBC") || *count > 4 {
            return Err("Invalid shader cache".into());
        }
        Self::new(
            source.bounds,
            &Pass {
                pixel: &code,
                colors: [None; 4],
                cache: Some((dir, *count)),
            },
        )
    }
    fn new(bounds: Rect, pass: &Pass<'_>) -> Result<Self> {
        // SAFETY: D3D calls receive valid descriptors and writable COM outputs.
        // Bytecode is built by FXC and immutable texels live through CreateTexture2D.
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let adapter = display_adapter(&factory, bounds)?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or("missing D3D device")?;
            let context = context.ok_or("missing immediate context")?;
            let (mut vs, mut ps, mut cb, mut sampler) = (None, None, None, None);
            device.CreateVertexShader(VS, None, Some(&mut vs))?;
            device.CreatePixelShader(pass.pixel, None, Some(&mut ps))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Inputs>() as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut cb),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut views = [None, None, None, None];
            for (i, (view, color)) in views.iter_mut().zip(&pass.colors).enumerate() {
                let data;
                let (width, height, rgba) = if let Some((dir, n)) = pass.cache {
                    if i >= n {
                        break;
                    }
                    data = wallengine_core::project::bounded(
                        &dir.join(format!("{i}.rgba")),
                        8 + 4096 * 4096 * 4,
                    )?;
                    if data.len() < 8 {
                        return Err("Incomplete texture".into());
                    }
                    let w = u32::from_le_bytes(data[..4].try_into()?);
                    let h = u32::from_le_bytes(data[4..8].try_into()?);
                    if !(1..=4096).contains(&w)
                        || !(1..=4096).contains(&h)
                        || data.len() != 8 + (w * h * 4) as usize
                    {
                        return Err("Invalid texture extent".into());
                    }
                    (w, h, &data[8..])
                } else if let Some(c) = color {
                    (1, 1, c.as_slice())
                } else {
                    continue;
                };
                let mut tex = None;
                let data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: rgba.as_ptr().cast(),
                    SysMemPitch: width * 4,
                    SysMemSlicePitch: width * height * 4,
                };
                device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Width: width,
                        Height: height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        SampleDesc: sample(),
                        Usage: D3D11_USAGE_IMMUTABLE,
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                        ..Default::default()
                    },
                    Some(&data),
                    Some(&mut tex),
                )?;
                device.CreateShaderResourceView(
                    &tex.ok_or("missing input texture")?,
                    None,
                    Some(view),
                )?;
            }
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(vs.as_ref(), None);
            context.PSSetShader(ps.as_ref(), None);
            context.PSSetConstantBuffers(0, Some(std::slice::from_ref(&cb)));
            context.PSSetShaderResources(0, Some(&views));
            context.PSSetSamplers(0, Some(&[sampler]));
            Ok(Self {
                device,
                context,
                constants: cb.ok_or("missing constant buffer")?,
                factory,
            })
        }
    }

    fn target(&self, source: &Source) -> Result<Target> {
        let size = extent(source.bounds, source.scale)?;
        let [w, h] = size;
        let hwnd = HWND(source.parent as _);
        // SAFETY: the host keeps this HWND alive until worker teardown. The
        // factory and device share an adapter and buffer 0 belongs to the chain.
        unsafe {
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            if (r.right, r.bottom) != (source.bounds.width, source.bounds.height) {
                return Err("shader client size mismatch".into());
            }
            let chain = self.factory.CreateSwapChainForHwnd(
                &self.device,
                hwnd,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: sample(),
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    ..Default::default()
                },
                None,
                None,
            )?;
            self.factory
                .MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            self.device
                .CreateRenderTargetView(&back, None, Some(&mut view))?;
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: w as f32,
                Height: h as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            LIVE.fetch_add(1, Ordering::Relaxed);
            info!(w, h, targets = live_targets(), "shader target allocated");
            Ok(Target { chain, view, size })
        }
    }

    fn draw(&self, target: &Target, inputs: &Inputs) {
        // SAFETY: the buffer is exactly one initialized Inputs record. The
        // immediate context and the bound view belong to this worker's device.
        unsafe {
            self.context.UpdateSubresource(
                &self.constants,
                0,
                None,
                std::ptr::from_ref(inputs).cast(),
                0,
                0,
            );
            self.context
                .OMSetRenderTargets(Some(std::slice::from_ref(&target.view)), None);
            self.context.Draw(3, 0);
        }
    }
}

fn sample() -> DXGI_SAMPLE_DESC {
    DXGI_SAMPLE_DESC {
        Count: 1,
        Quality: 0,
    }
}

pub const PREVIEW: &[u8] = include_bytes!("../shaders/aurora.png");
pub fn preview(source: Source) -> Result<Vec<u8>> {
    let pipeline = Pipeline::load(&source)?;
    let target = pipeline.target(&source)?;
    let inputs = Playback {
        seconds: 1.,
        frame: 30,
    }
    .inputs(source.bounds, target.size, [480, 270]);
    pipeline.draw(&target, &inputs);
    let mut pixels = pipeline.readback(&target)?;
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    Ok(pixels)
}
impl Pipeline {
    fn readback(&self, target: &Target) -> Result<Vec<u8>> {
        let [w, h] = target.size;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        // SAFETY: both textures have identical extents and format. Map grants
        // readable rows of at least width * 4 bytes until the matching Unmap.
        unsafe {
            let back: ID3D11Texture2D = target.chain.GetBuffer(0)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut desc);
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.ok_or("missing preview texture")?;
            self.context.CopyResource(&staging, &back);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for y in 0..h {
                let row = mapped
                    .pData
                    .cast::<u8>()
                    .add(y as usize * mapped.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, w as usize * 4));
            }
            self.context.Unmap(&staging, 0);
        }
        Ok(pixels)
    }
}
pub struct Shader {
    source: Source,
    pipeline: Pipeline,
    target: Option<Target>,
    start: Playback,
    clock: Option<Instant>,
    frames: u32,
}
impl Shader {
    fn position(&self) -> Playback {
        Playback {
            seconds: self.start.seconds + self.clock.map_or(0., |t| t.elapsed().as_secs_f64()),
            frame: self.start.frame.wrapping_add(self.frames),
        }
    }
    fn release(&mut self) {
        // SAFETY: only the render worker uses this immediate context. Clear
        // its references before dropping the view and the swap chain.
        unsafe {
            self.pipeline.context.ClearState();
            self.target = None;
            self.pipeline.context.Flush();
        }
    }
}
impl Drop for Shader {
    fn drop(&mut self) {
        self.release();
    }
}
impl Renderer for Shader {
    type Source = Source;
    type Position = Playback;
    type Error = super::Failure;
    fn init(source: Source) -> Result<Self> {
        Self::resume(source, Playback::default())
    }
    fn resume(source: Source, start: Playback) -> Result<Self> {
        extent(source.bounds, source.scale)?;
        let pipeline = Pipeline::load(&source)?;
        Ok(Self {
            source,
            start,
            pipeline,
            target: None,
            clock: None,
            frames: 0,
        })
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        let bounds = Rect {
            width: width.try_into()?,
            height: height.try_into()?,
            ..self.source.bounds
        };
        extent(bounds, self.source.scale)?;
        if self.source.bounds != bounds {
            self.release();
            self.source.bounds = bounds;
            self.pipeline = Pipeline::load(&self.source)?;
        }
        Ok(())
    }
    fn frame(&mut self) -> Result<bool> {
        if self.target.is_none() {
            self.target = Some(self.pipeline.target(&self.source)?);
        }
        let target = self.target.as_ref().ok_or("shader target missing")?;
        let mut cursor = POINT::default();
        // SAFETY: valid writable point. An inaccessible input desktop can deny cursor access.
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            cursor = POINT {
                x: -100000,
                y: -100000,
            };
        }
        let inputs = self
            .position()
            .inputs(self.source.bounds, target.size, [cursor.x, cursor.y]);
        self.pipeline.draw(target, &inputs);

        // SAFETY: the worker owns the chain and the UI thread retains the HWND.
        let status = unsafe { target.chain.Present(0, DXGI_PRESENT(0)) };
        status.ok()?;
        if status == DXGI_STATUS_OCCLUDED {
            return Err("shader surface occluded".into());
        }
        if self.frames == 0 {
            info!(?inputs, "shader first present");
            self.clock = Some(Instant::now());
        }
        self.frames = self.frames.wrapping_add(1);
        Ok(true)
    }
    fn pause(self) -> Result<Playback> {
        let pos = self.position();
        info!(
            ?pos,
            frames = self.frames,
            elapsed = self.clock.map_or(0., |t| t.elapsed().as_secs_f64()),
            "shader paused"
        );
        self.destroy();
        Ok(pos)
    }
    fn destroy(self) {
        drop(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn embedded_shader_assets() {
        assert!(PS.starts_with(b"DXBC"));
        assert!(VS.starts_with(b"DXBC"));
        assert!(PREVIEW.starts_with(b"\x89PNG"));
        assert!(AURORA.colors.iter().all(Option::is_some));
    }

    #[test]
    #[ignore = "requires an interactive desktop with a hardware D3D11 adapter"]
    fn hardware_inputs_resize_and_release() -> Result<()> {
        // SAFETY: test owns the hidden built-in STATIC window on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Shader test"),
                WS_POPUP,
                0,
                0,
                320,
                180,
                None,
                None,
                None,
                None,
            )?
        };
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 320,
            height: 180,
        };
        let source = || Source {
            parent: hwnd.0 as isize,
            bounds,
            scale: 1.,
            cache: None,
        };
        // Vertex bytecode cannot be accepted as a replacement pixel stage.
        assert!(
            Pipeline::new(
                bounds,
                &Pass {
                    pixel: VS,
                    ..AURORA
                }
            )
            .is_err()
        );
        assert_eq!(live_targets(), 0);
        let renderer = Shader::init(source())?;
        assert_eq!(live_targets(), 0);
        let capture = |p: &Pipeline, t: &Target, seconds, frame, cursor| {
            let inputs = Playback { seconds, frame }.inputs(bounds, t.size, cursor);
            p.draw(t, &inputs);
            p.readback(t)
        };
        let baseline = {
            let p = &renderer.pipeline;
            let t = p.target(&source())?;
            let image = capture(p, &t, 0., 0, [0, 0])?;
            assert_eq!(image.len(), 320 * 180 * 4);
            for i in [0, 319, 320 * 179, 320 * 180 - 1] {
                assert!(image[i * 4..i * 4 + 3].iter().any(|&v| v > 0));
            }
            for (time, frame, mouse) in [(2., 0, [0, 0]), (0., 40, [0, 0]), (0., 0, [200, 70])] {
                assert!(image != capture(p, &t, time, frame, mouse)?);
            }
            image
        };
        drop(renderer);
        for index in 0..4 {
            let mut pass = AURORA;
            pass.colors[index] = None;
            let p = Pipeline::new(bounds, &pass)?;
            let t = p.target(&source())?;
            assert!(baseline != capture(&p, &t, 0., 0, [0, 0])?);
        }
        let mut renderer = Shader::init(source())?;
        renderer.frame()?;
        assert_eq!(live_targets(), 1);
        // SAFETY: the private test HWND remains owned by this thread.
        unsafe {
            SetWindowPos(hwnd, None, 0, 0, 640, 360, SWP_NOACTIVATE | SWP_NOZORDER)?;
        }
        renderer.resize(640, 360)?;
        assert_eq!(live_targets(), 0);
        renderer.frame()?;
        let saved = renderer.pause()?;
        assert_eq!(saved.frame, 2);
        assert_eq!(live_targets(), 0);
        let mut resumed = Shader::resume(source(), saved)?;
        assert_eq!(resumed.position().seconds, saved.seconds);
        assert_eq!(resumed.position().frame, 2);
        // Deliberately mismatched client size must fail before presentation.
        assert!(resumed.frame().is_err());
        drop(resumed);
        assert_eq!(live_targets(), 0);
        // SAFETY: every renderer and chain associated with this HWND is gone.
        unsafe {
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }
}
