//! Drawing primitives shared by the compositor, filters, transitions and output
//! conversion.

use recadra_core::{Affine2, Error, Result, Rgba, Size};
use recadra_scenes::transform::Placement;
use recadra_scenes::{ScaleFilter, TransitionKind, TransitionSettings};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D11::*;

use crate::device::Gpu;
use crate::texture::{Picture, Texture};
use crate::yuv::Matrix3x4;

/// Constants of one pass. See the shader sources for the meaning of each entry.
pub(crate) type Params = [[f32; 4]; 8];

/// One source on the canvas.
#[derive(Clone)]
pub struct Layer {
    pub picture: Picture,
    pub placement: Placement,
    pub filter: ScaleFilter,
    pub opacity: f32,
}

macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
    };
}

/// Pixel shaders for passes over a whole texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pass {
    Nv12,
    Yuy2,
    Premultiply,
    ColorCorrection,
    ChromaKey,
    Sharpen,
    Transition,
    Luma,
    Chroma,
}

pub struct Renderer {
    layer_vs: ID3D11VertexShader,
    full_vs: ID3D11VertexShader,
    sampled: ID3D11PixelShader,
    bicubic: ID3D11PixelShader,
    lanczos: ID3D11PixelShader,
    area: ID3D11PixelShader,
    passes: Vec<ID3D11PixelShader>,
    params: ID3D11Buffer,
    point: ID3D11SamplerState,
    linear: ID3D11SamplerState,
    over: ID3D11BlendState,
    no_cull: ID3D11RasterizerState,
}

/// Order of `Pass`.
const PASSES: [&[u8]; 9] = [
    shader!("ps_nv12"),
    shader!("ps_yuy2"),
    shader!("ps_premultiply"),
    shader!("ps_color_correction"),
    shader!("ps_chroma_key"),
    shader!("ps_sharpen"),
    shader!("ps_transition"),
    shader!("ps_luma"),
    shader!("ps_chroma"),
];

fn created<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| Error::internal("Direct3D returned no object."))
}

impl Renderer {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let device = gpu.device();
        // SAFETY: the bytecode comes from the build script and all descriptions are
        // complete. Every output is checked.
        unsafe {
            let vertex = |code: &[u8]| {
                let mut shader = None;
                device.CreateVertexShader(code, None, Some(&mut shader))?;
                created(shader)
            };
            let pixel = |code: &[u8]| {
                let mut shader = None;
                device.CreatePixelShader(code, None, Some(&mut shader))?;
                created(shader)
            };
            let sampler = |filter| {
                let desc = D3D11_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                };
                let mut state = None;
                device.CreateSamplerState(&desc, Some(&mut state))?;
                created(state)
            };

            let mut params = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Params>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut params),
            )?;

            // Premultiplied "over": result = source + target * (1 - alpha).
            let mut blend = D3D11_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut over = None;
            device.CreateBlendState(&blend, Some(&mut over))?;

            let mut no_cull = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut no_cull),
            )?;

            Ok(Self {
                layer_vs: vertex(shader!("vs_layer"))?,
                full_vs: vertex(shader!("vs_full"))?,
                sampled: pixel(shader!("ps_sampled"))?,
                bicubic: pixel(shader!("ps_bicubic"))?,
                lanczos: pixel(shader!("ps_lanczos"))?,
                area: pixel(shader!("ps_area"))?,
                passes: PASSES.into_iter().map(pixel).collect::<Result<_>>()?,
                params: created(params)?,
                point: sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?,
                linear: sampler(D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT)?,
                over: created(over)?,
                no_cull: created(no_cull)?,
            })
        }
    }

    fn set_params(&self, gpu: &Gpu, params: &Params) -> Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the buffer is dynamic and exactly as large as `Params`. It is
        // unmapped before it is used.
        unsafe {
            gpu.context().Map(
                &self.params,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            mapped.pData.cast::<Params>().write_unaligned(*params);
            gpu.context().Unmap(&self.params, 0);
        }
        Ok(())
    }

    /// Selects a render target and the state that all passes share.
    fn bind(&self, gpu: &Gpu, target: &ID3D11RenderTargetView, size: Size, blend: bool) {
        let c = gpu.context();
        let viewport = D3D11_VIEWPORT {
            Width: size.width as f32,
            Height: size.height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        // SAFETY: all objects belong to this device. Inputs are cleared first, since
        // a texture must not be read and written at the same time.
        unsafe {
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.OMSetBlendState(blend.then_some(&self.over), None, u32::MAX);
            c.RSSetViewports(Some(&[viewport]));
            c.RSSetState(&self.no_cull);
            c.VSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
        }
    }

    /// Clears `target` and draws the layers, given from back to front.
    pub fn compose(
        &self,
        gpu: &Gpu,
        target: &Texture,
        background: [f32; 4],
        layers: &[Layer],
    ) -> Result<()> {
        let view = target.render_view()?;
        // SAFETY: valid view on this device.
        unsafe { gpu.context().ClearRenderTargetView(view, &background) };
        self.draw_layers(gpu, view, target.size(), layers)
    }

    pub(crate) fn draw_layers(
        &self,
        gpu: &Gpu,
        view: &ID3D11RenderTargetView,
        size: Size,
        layers: &[Layer],
    ) -> Result<()> {
        self.bind(gpu, view, size, true);
        let c = gpu.context();
        for layer in layers {
            let Placement {
                matrix: m,
                source_rect,
                ..
            } = layer.placement;
            let source = layer.picture.size;
            if layer.opacity <= 0.0 || source.is_empty() {
                continue;
            }
            let filter = effective_filter(layer);
            self.set_params(
                gpu,
                &params(&[
                    [m.a, m.b, m.c, m.d],
                    [m.tx, m.ty, size.width as f32, size.height as f32],
                    source_rect,
                    [
                        source.width as f32,
                        source.height as f32,
                        layer.opacity.min(1.0),
                        layer.picture.opaque as u8 as f32,
                    ],
                ]),
            )?;
            let (shader, sampler) = match filter {
                ScaleFilter::Point => (&self.sampled, &self.point),
                ScaleFilter::Bilinear => (&self.sampled, &self.linear),
                ScaleFilter::Bicubic => (&self.bicubic, &self.linear),
                ScaleFilter::Lanczos => (&self.lanczos, &self.linear),
                ScaleFilter::Area => (&self.area, &self.linear),
            };
            // SAFETY: all objects belong to this device.
            unsafe {
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                c.VSSetShader(&self.layer_vs, None);
                c.PSSetShader(shader, None);
                c.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
                c.PSSetShaderResources(0, Some(&[Some(layer.picture.view.clone())]));
                c.Draw(4, 0);
            }
        }
        Ok(())
    }

    /// Runs a shader over the whole target.
    pub(crate) fn run_pass(
        &self,
        gpu: &Gpu,
        pass: Pass,
        target: &Texture,
        inputs: [Option<&ID3D11ShaderResourceView>; 2],
        values: &Params,
    ) -> Result<()> {
        self.bind(gpu, target.render_view()?, target.size(), false);
        self.set_params(gpu, values)?;
        let c = gpu.context();
        // SAFETY: all objects belong to this device.
        unsafe {
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.full_vs, None);
            c.PSSetShader(&self.passes[pass as usize], None);
            c.PSSetSamplers(
                0,
                Some(&[Some(self.point.clone()), Some(self.linear.clone())]),
            );
            c.PSSetShaderResources(0, Some(&[inputs[0].cloned(), inputs[1].cloned()]));
            c.Draw(3, 0);
        }
        Ok(())
    }

    /// Scales a whole picture onto a target of any size.
    pub fn scale(
        &self,
        gpu: &Gpu,
        picture: &Picture,
        target: &Texture,
        filter: ScaleFilter,
    ) -> Result<()> {
        self.compose(
            gpu,
            target,
            [0.0; 4],
            &[stretch(picture, target.size(), filter)],
        )
    }

    /// Mixes two pictures of the target's size. `progress` runs from 0 to 1.
    pub fn transition(
        &self,
        gpu: &Gpu,
        target: &Texture,
        from: &Picture,
        to: &Picture,
        settings: &TransitionSettings,
        progress: f32,
    ) -> Result<()> {
        let (mode, direction) = match settings.kind {
            TransitionKind::Cut | TransitionKind::Fade => (0.0, 0.0),
            TransitionKind::FadeToColor => (1.0, 0.0),
            TransitionKind::SlideLeft => (2.0, -1.0),
            TransitionKind::SlideRight => (2.0, 1.0),
            TransitionKind::WipeLeft => (3.0, -1.0),
            TransitionKind::WipeRight => (3.0, 1.0),
        };
        let progress = if settings.kind == TransitionKind::Cut {
            1.0
        } else {
            progress.clamp(0.0, 1.0)
        };
        let values = params(&[
            [progress, mode, direction, 0.0],
            settings.color.to_premultiplied(),
        ]);
        self.run_pass(
            gpu,
            Pass::Transition,
            target,
            [Some(&from.view), Some(&to.view)],
            &values,
        )
    }

    /// Draws a picture into the preview, centred and with its aspect ratio kept.
    pub fn draw_preview(
        &self,
        gpu: &Gpu,
        view: &ID3D11RenderTargetView,
        size: Size,
        picture: &Picture,
        surround: Rgba,
    ) -> Result<()> {
        let area = picture.size.fit_inside(size);
        // Whole pixels keep the outer edge sharp.
        let (x, y) = (area.x.round(), area.y.round());
        let (w, h) = (area.width.round().max(1.0), area.height.round().max(1.0));
        let mut layer = stretch(
            picture,
            Size::new(w as u32, h as u32),
            ScaleFilter::Bilinear,
        );
        layer.placement.matrix = layer.placement.matrix.then(Affine2::translate(x, y));
        // SAFETY: valid view on this device.
        unsafe {
            gpu.context()
                .ClearRenderTargetView(view, &surround.to_f32())
        };
        self.draw_layers(gpu, view, size, &[layer])
    }

    /// Releases references to textures that are about to be destroyed or resized.
    pub fn unbind(&self, gpu: &Gpu) {
        // SAFETY: resets all pipeline state. Every pass sets what it needs.
        unsafe { gpu.context().ClearState() };
    }
}

/// Fills the unused rest of the constants with zero.
pub(crate) fn params(used: &[[f32; 4]]) -> Params {
    let mut all = Params::default();
    all[..used.len()].copy_from_slice(used);
    all
}

pub(crate) fn matrix_params(matrix: &Matrix3x4, extra: [f32; 4]) -> Params {
    params(&[matrix[0], matrix[1], matrix[2], extra])
}

fn stretch(picture: &Picture, size: Size, filter: ScaleFilter) -> Layer {
    let (w, h) = (picture.size.width as f32, picture.size.height as f32);
    Layer {
        picture: picture.clone(),
        placement: Placement {
            matrix: Affine2::scale(size.width as f32, size.height as f32),
            source_rect: [0.0, 0.0, w, h],
            size: recadra_core::Vec2::new(size.width as f32, size.height as f32),
        },
        filter,
        opacity: 1.0,
    }
}

/// Chooses a filter that gives a correct result at the actual scale.
fn effective_filter(layer: &Layer) -> ScaleFilter {
    if layer.picture.uniform || layer.filter == ScaleFilter::Point {
        return ScaleFilter::Point;
    }
    let Placement {
        matrix: m,
        source_rect: [l, t, r, b],
        ..
    } = layer.placement;
    let (sw, sh) = ((r - l).abs(), (b - t).abs());
    let unrotated = m.b.abs() < 1e-3 && m.c.abs() < 1e-3;
    let whole = |v: f32| (v - v.round()).abs() < 1e-3;
    if unrotated
        && (m.a.abs() - sw).abs() < 1e-3
        && (m.d.abs() - sh).abs() < 1e-3
        && [m.tx, m.ty, l, t].into_iter().all(whole)
    {
        // One source pixel per canvas pixel. Copying keeps text perfectly sharp.
        return ScaleFilter::Point;
    }
    // The other filters look at a fixed number of pixels. Below half size they
    // would skip some, which makes fine details flicker.
    let (width, height) = (m.a.hypot(m.b), m.c.hypot(m.d));
    if width < sw * 0.5 || height < sh * 0.5 {
        ScaleFilter::Area
    } else {
        layer.filter
    }
}

/// Clips a rectangle to a texture for copying.
pub fn clip_rect(rect: RECT, size: Size) -> Option<D3D11_BOX> {
    let left = rect.left.clamp(0, size.width as i32) as u32;
    let top = rect.top.clamp(0, size.height as i32) as u32;
    let right = rect.right.clamp(0, size.width as i32) as u32;
    let bottom = rect.bottom.clamp(0, size.height as i32) as u32;
    (left < right && top < bottom).then_some(D3D11_BOX {
        left,
        top,
        front: 0,
        right,
        bottom,
        back: 1,
    })
}
