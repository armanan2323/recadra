//! Textures and pictures.

use recadra_core::{Context, Error, Result, Size};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::device::Gpu;

/// Pixel layouts used by the compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    /// 8 bits per channel, the format of the canvas and of captured windows.
    Bgra,
    Rgba,
    /// One 8-bit channel, for luma.
    R8,
    /// Two 8-bit channels, for chroma.
    Rg8,
}

impl TextureFormat {
    pub(crate) fn raw(self) -> DXGI_FORMAT {
        match self {
            Self::Bgra => DXGI_FORMAT_B8G8R8A8_UNORM,
            Self::Rgba => DXGI_FORMAT_R8G8B8A8_UNORM,
            Self::R8 => DXGI_FORMAT_R8_UNORM,
            Self::Rg8 => DXGI_FORMAT_R8G8_UNORM,
        }
    }

    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Bgra | Self::Rgba => 4,
            Self::Rg8 => 2,
            Self::R8 => 1,
        }
    }
}

/// Something that can be drawn. Clones share the same texture.
#[derive(Clone)]
pub struct Picture {
    pub view: ID3D11ShaderResourceView,
    pub size: Size,
    /// Colors are premultiplied by alpha unless the picture is opaque.
    pub opaque: bool,
    /// All pixels have the same color, so no filtering is needed.
    pub uniform: bool,
}

/// A texture that can be rendered to and drawn from.
#[derive(Clone)]
pub struct Texture {
    pub(crate) texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    target: Option<ID3D11RenderTargetView>,
    size: Size,
    format: TextureFormat,
}

fn description(size: Size, format: TextureFormat) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format.raw(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

pub(crate) fn create(
    gpu: &Gpu,
    desc: &D3D11_TEXTURE2D_DESC,
    data: Option<&D3D11_SUBRESOURCE_DATA>,
) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: the description is complete. Callers guarantee that `data` covers the
    // whole texture.
    unsafe {
        gpu.device()
            .CreateTexture2D(desc, data.map(|d| d as *const _), Some(&mut texture))
    }
    .context("The graphics card could not provide memory for a picture.")?;
    texture.ok_or_else(|| Error::internal("Direct3D returned no texture."))
}

/// Creates a view for drawing from a texture.
pub fn shader_view(gpu: &Gpu, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
    let mut view = None;
    // SAFETY: valid texture that was created with the shader resource flag. The
    // call fails cleanly otherwise.
    unsafe {
        gpu.device()
            .CreateShaderResourceView(texture, None, Some(&mut view))
    }?;
    view.ok_or_else(|| Error::internal("Direct3D returned no view."))
}

impl Texture {
    /// An empty texture that can be rendered to.
    pub fn target(gpu: &Gpu, size: Size, format: TextureFormat) -> Result<Self> {
        let mut desc = description(size, format);
        desc.BindFlags |= D3D11_BIND_RENDER_TARGET.0 as u32;
        let texture = create(gpu, &desc, None)?;
        let view = shader_view(gpu, &texture)?;
        let mut target = None;
        // SAFETY: the texture was created with the render target flag.
        unsafe {
            gpu.device()
                .CreateRenderTargetView(&texture, None, Some(&mut target))
        }?;
        Ok(Self {
            texture,
            view,
            target,
            size,
            format,
        })
    }

    /// A texture filled with `pixels`. Rows are `stride` bytes apart.
    pub fn from_pixels(
        gpu: &Gpu,
        size: Size,
        format: TextureFormat,
        pixels: &[u8],
        stride: usize,
    ) -> Result<Self> {
        check_pixels(size, format, pixels, stride)?;
        let desc = description(size, format);
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: stride as u32,
            SysMemSlicePitch: 0,
        };
        let texture = create(gpu, &desc, Some(&data))?;
        let view = shader_view(gpu, &texture)?;
        Ok(Self {
            texture,
            view,
            target: None,
            size,
            format,
        })
    }

    /// Replaces the content. The size must stay the same.
    pub fn update(&self, gpu: &Gpu, pixels: &[u8], stride: usize) -> Result<()> {
        check_pixels(self.size, self.format, pixels, stride)?;
        // SAFETY: `check_pixels` made sure that the slice covers every row.
        unsafe {
            gpu.context().UpdateSubresource(
                &self.texture,
                0,
                None,
                pixels.as_ptr().cast(),
                stride as u32,
                0,
            );
        }
        Ok(())
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn format(&self) -> TextureFormat {
        self.format
    }

    pub fn raw(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    pub(crate) fn view(&self) -> &ID3D11ShaderResourceView {
        &self.view
    }

    pub(crate) fn render_view(&self) -> Result<&ID3D11RenderTargetView> {
        self.target
            .as_ref()
            .ok_or_else(|| Error::internal("This texture is read-only."))
    }

    pub fn picture(&self, opaque: bool) -> Picture {
        Picture {
            view: self.view.clone(),
            size: self.size,
            opaque,
            uniform: false,
        }
    }
}

fn check_pixels(size: Size, format: TextureFormat, pixels: &[u8], stride: usize) -> Result<()> {
    let row = size.width as usize * format.bytes_per_pixel();
    let needed = stride * (size.height as usize).saturating_sub(1) + row;
    if size.is_empty() || stride < row || pixels.len() < needed {
        return Err(Error::internal("The picture data does not match its size."));
    }
    Ok(())
}

/// Returns the texture in `slot`, replacing it when size or format differ.
pub fn reuse<'a>(
    slot: &'a mut Option<Texture>,
    gpu: &Gpu,
    size: Size,
    format: TextureFormat,
) -> Result<&'a Texture> {
    if slot
        .as_ref()
        .is_none_or(|t| t.size != size || t.format != format)
    {
        *slot = Some(Texture::target(gpu, size, format)?);
    }
    slot.as_ref().ok_or_else(|| Error::internal("No texture."))
}
