//! Moves finished frames from the GPU to system memory for encoders and
//! screenshots.

use recadra_core::{Context, Error, Result, Size};
use recadra_scenes::ScaleFilter;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use crate::device::Gpu;
use crate::renderer::{Pass, Renderer, matrix_params};
use crate::texture::{Picture, Texture, TextureFormat, create, reuse};
use crate::yuv::YuvFormat;

/// Frames in flight. The GPU finishes a frame well within the time of two others,
/// so reading the oldest one normally does not wait.
const RING: usize = 3;

fn staging(gpu: &Gpu, size: Size, format: TextureFormat) -> Result<ID3D11Texture2D> {
    create(
        gpu,
        &D3D11_TEXTURE2D_DESC {
            Width: size.width,
            Height: size.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format.raw(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        },
        None,
    )
}

/// Rows of one mapped plane.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    data: &'a [u8],
    pub stride: usize,
    row_bytes: usize,
}

impl<'a> Plane<'a> {
    pub fn rows(self) -> impl Iterator<Item = &'a [u8]> {
        self.data
            .chunks(self.stride)
            .map(move |row| &row[..self.row_bytes])
    }

    /// Copies all rows into a buffer with its own stride.
    pub fn copy_to(self, target: &mut [u8], stride: usize) {
        if stride == self.stride && target.len() >= self.data.len() {
            target[..self.data.len()].copy_from_slice(self.data);
            return;
        }
        for (from, to) in self.rows().zip(target.chunks_mut(stride)) {
            to[..self.row_bytes].copy_from_slice(from);
        }
    }
}

/// Maps a staging texture while `read` runs.
fn with_mapped<R>(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
    size: Size,
    format: TextureFormat,
    read: impl FnOnce(Plane<'_>) -> R,
) -> Result<R> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: a staging texture with read access. Mapping waits until the GPU has
    // finished writing.
    unsafe {
        gpu.context()
            .Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
    }
    .context("A finished frame could not be read from the graphics card.")?;
    let stride = mapped.RowPitch as usize;
    let row_bytes = size.width as usize * format.bytes_per_pixel();
    let len = stride * (size.height as usize - 1) + row_bytes;
    // SAFETY: the mapping covers all rows. The slice does not outlive this function
    // and the texture is unmapped after its last use.
    let data = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), len) };
    let result = read(Plane {
        data,
        stride,
        row_bytes,
    });
    // SAFETY: mapped above.
    unsafe { gpu.context().Unmap(texture, 0) };
    Ok(result)
}

struct Slot<T> {
    luma: ID3D11Texture2D,
    chroma: ID3D11Texture2D,
    /// What the caller attached to the frame that is waiting here.
    tag: Option<T>,
}

/// Converts canvas pictures to NV12 of a fixed size and hands them out one or two
/// frames later.
pub struct Nv12Readback<T> {
    size: Size,
    format: YuvFormat,
    filter: ScaleFilter,
    scaled: Option<Texture>,
    luma: Texture,
    chroma: Texture,
    slots: Vec<Slot<T>>,
    next: usize,
}

impl<T> Nv12Readback<T> {
    /// `size` must be even in both directions.
    pub fn new(gpu: &Gpu, size: Size, format: YuvFormat, filter: ScaleFilter) -> Result<Self> {
        if size.is_empty() || !size.width.is_multiple_of(2) || !size.height.is_multiple_of(2) {
            return Err(Error::invalid("The output size must use even numbers."));
        }
        let half = Size::new(size.width / 2, size.height / 2);
        let slots = (0..RING)
            .map(|_| {
                Ok(Slot {
                    luma: staging(gpu, size, TextureFormat::R8)?,
                    chroma: staging(gpu, half, TextureFormat::Rg8)?,
                    tag: None,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            size,
            format,
            filter,
            scaled: None,
            luma: Texture::target(gpu, size, TextureFormat::R8)?,
            chroma: Texture::target(gpu, half, TextureFormat::Rg8)?,
            slots,
            next: 0,
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Starts converting `canvas`. Returns `false` when all slots are waiting to be
    /// read, which cannot happen if [`Self::take`] is called once per frame.
    pub fn submit(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        canvas: &Picture,
        tag: T,
    ) -> Result<bool> {
        if self.slots[self.next].tag.is_some() {
            return Ok(false);
        }
        let source = if canvas.size == self.size {
            canvas.clone()
        } else {
            let target = reuse(&mut self.scaled, gpu, self.size, TextureFormat::Bgra)?;
            renderer.scale(gpu, canvas, target, self.filter)?;
            target.picture(true)
        };
        let size = [self.size.width as f32, self.size.height as f32, 0.0, 0.0];
        let values = matrix_params(&self.format.from_rgb(), size);
        let input = [Some(&source.view), None];
        renderer.run_pass(gpu, Pass::Luma, &self.luma, input, &values)?;
        renderer.run_pass(gpu, Pass::Chroma, &self.chroma, input, &values)?;
        let slot = &mut self.slots[self.next];
        // SAFETY: each pair has the same size and format. Flushing starts the work
        // now, so that it is finished when the frame is read.
        unsafe {
            gpu.context().CopyResource(&slot.luma, self.luma.raw());
            gpu.context().CopyResource(&slot.chroma, self.chroma.raw());
            gpu.context().Flush();
        }
        slot.tag = Some(tag);
        self.next = (self.next + 1) % RING;
        Ok(true)
    }

    /// Number of frames that were submitted but not read.
    pub fn pending(&self) -> usize {
        self.slots.iter().filter(|s| s.tag.is_some()).count()
    }

    /// Reads the oldest frame if at least `keep` newer ones are in flight. Use 1
    /// during normal operation and 0 to drain at the end.
    pub fn take<R>(
        &mut self,
        gpu: &Gpu,
        keep: usize,
        read: impl FnOnce(T, Plane<'_>, Plane<'_>) -> R,
    ) -> Result<Option<R>> {
        if self.pending() <= keep {
            return Ok(None);
        }
        let oldest = (0..RING)
            .map(|n| (self.next + n) % RING)
            .find(|i| self.slots[*i].tag.is_some())
            .ok_or_else(|| Error::internal("No frame is waiting."))?;
        let half = Size::new(self.size.width / 2, self.size.height / 2);
        let slot = &mut self.slots[oldest];
        let Some(tag) = slot.tag.take() else {
            return Ok(None);
        };
        let (luma, chroma) = (&slot.luma, &slot.chroma);
        with_mapped(gpu, luma, self.size, TextureFormat::R8, |y| {
            with_mapped(gpu, chroma, half, TextureFormat::Rg8, |uv| read(tag, y, uv))
        })?
        .map(Some)
    }
}

/// Copies a texture to system memory as tightly packed BGRA rows. Waits for the
/// GPU, so it is only meant for screenshots and tests.
pub fn read_pixels(gpu: &Gpu, texture: &Texture) -> Result<Vec<u8>> {
    let (size, format) = (texture.size(), texture.format());
    let copy = staging(gpu, size, format)?;
    // SAFETY: both textures have the same size and format.
    unsafe { gpu.context().CopyResource(&copy, texture.raw()) };
    with_mapped(gpu, &copy, size, format, |plane| {
        plane.rows().flatten().copied().collect()
    })
}
