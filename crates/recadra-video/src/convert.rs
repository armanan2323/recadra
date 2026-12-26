//! Conversion of uploaded camera and media frames to BGRA.

use recadra_core::{Result, Size};

use crate::device::Gpu;
use crate::renderer::{Pass, Renderer, matrix_params, params};
use crate::texture::{Picture, Texture, TextureFormat, reuse};
use crate::yuv::YuvFormat;

/// Pixels of a frame in system memory.
pub enum FramePixels<'a> {
    /// Full-size luma and half-size interleaved chroma.
    Nv12 {
        luma: &'a [u8],
        luma_stride: usize,
        chroma: &'a [u8],
        chroma_stride: usize,
        format: YuvFormat,
    },
    /// Two pixels per four bytes.
    Yuy2 {
        data: &'a [u8],
        stride: usize,
        format: YuvFormat,
    },
    /// Straight alpha, or no alpha when `opaque`.
    Bgra {
        data: &'a [u8],
        stride: usize,
        opaque: bool,
    },
}

/// Uploads frames of one source and keeps its textures for the next frame.
#[derive(Default)]
pub struct FrameUploader {
    planes: [Option<Texture>; 2],
    output: Option<Texture>,
}

fn upload(
    slot: &mut Option<Texture>,
    gpu: &Gpu,
    size: Size,
    format: TextureFormat,
    data: &[u8],
    stride: usize,
) -> Result<Texture> {
    match slot {
        Some(t) if t.size() == size && t.format() == format => t.update(gpu, data, stride)?,
        _ => *slot = Some(Texture::from_pixels(gpu, size, format, data, stride)?),
    }
    slot.clone()
        .ok_or_else(|| recadra_core::Error::internal("No texture."))
}

impl FrameUploader {
    pub fn upload(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        size: Size,
        pixels: &FramePixels<'_>,
    ) -> Result<Picture> {
        let half = |v: u32| v.div_ceil(2);
        match *pixels {
            FramePixels::Nv12 {
                luma,
                luma_stride,
                chroma,
                chroma_stride,
                format,
            } => {
                let y = upload(
                    &mut self.planes[0],
                    gpu,
                    size,
                    TextureFormat::R8,
                    luma,
                    luma_stride,
                )?;
                let half_size = Size::new(half(size.width), half(size.height));
                let uv = upload(
                    &mut self.planes[1],
                    gpu,
                    half_size,
                    TextureFormat::Rg8,
                    chroma,
                    chroma_stride,
                )?;
                let target = reuse(&mut self.output, gpu, size, TextureFormat::Bgra)?;
                let values = matrix_params(&format.to_rgb(), [0.0; 4]);
                renderer.run_pass(
                    gpu,
                    Pass::Nv12,
                    target,
                    [Some(y.view()), Some(uv.view())],
                    &values,
                )?;
                Ok(target.picture(true))
            }
            FramePixels::Yuy2 {
                data,
                stride,
                format,
            } => {
                let packed = Size::new(half(size.width), size.height);
                let source = upload(
                    &mut self.planes[0],
                    gpu,
                    packed,
                    TextureFormat::Rgba,
                    data,
                    stride,
                )?;
                let target = reuse(&mut self.output, gpu, size, TextureFormat::Bgra)?;
                let values = matrix_params(&format.to_rgb(), [0.0; 4]);
                renderer.run_pass(
                    gpu,
                    Pass::Yuy2,
                    target,
                    [Some(source.view()), None],
                    &values,
                )?;
                Ok(target.picture(true))
            }
            FramePixels::Bgra {
                data,
                stride,
                opaque,
            } => {
                let source = upload(
                    &mut self.planes[0],
                    gpu,
                    size,
                    TextureFormat::Bgra,
                    data,
                    stride,
                )?;
                if opaque {
                    return Ok(source.picture(true));
                }
                let target = reuse(&mut self.output, gpu, size, TextureFormat::Bgra)?;
                renderer.run_pass(
                    gpu,
                    Pass::Premultiply,
                    target,
                    [Some(source.view()), None],
                    &params(&[]),
                )?;
                Ok(target.picture(false))
            }
        }
    }
}
