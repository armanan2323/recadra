//! Desktop Duplication, the fallback for displays.
//!
//! Frames do not contain the mouse pointer, so it is drawn here.

use rift_core::{Affine2, Context, Error, ErrorKind, Result, Size, Vec2};
use rift_devices::DisplayInfo;
use rift_scenes::ScaleFilter;
use rift_scenes::transform::Placement;
use rift_video::texture::reuse;
use rift_video::{Gpu, Layer, Picture, Renderer, Texture, TextureFormat};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::core::Interface;

use crate::{InputStatus, VideoInput};

struct Pointer {
    shape: Texture,
    position: (i32, i32),
    visible: bool,
}

pub struct DuplicationInput {
    output: IDXGIOutput1,
    duplication: Option<IDXGIOutputDuplication>,
    cursor: bool,
    pointer: Option<Pointer>,
    pointer_moved: bool,
    desktop: Option<Texture>,
    combined: Option<Texture>,
    failures: u32,
}

/// Finds the output of the adapter in use that shows the given monitor.
fn find_output(gpu: &Gpu, monitor: HMONITOR) -> Result<IDXGIOutput1> {
    // SAFETY: valid interfaces. Enumeration stops at the first error.
    unsafe {
        let adapter = gpu.device().cast::<IDXGIDevice>()?.GetAdapter()?;
        for index in 0.. {
            let Ok(output) = adapter.EnumOutputs(index) else {
                break;
            };
            if output.GetDesc()?.Monitor == monitor {
                return Ok(output.cast()?);
            }
        }
    }
    Err(Error::unsupported(
        "The display is connected to another graphics card. Use the other capture method.",
    ))
}

impl DuplicationInput {
    pub fn open(gpu: &Gpu, display: &DisplayInfo, cursor: bool) -> Result<Self> {
        let output = find_output(gpu, HMONITOR(display.handle as *mut _))?;
        let mut input = Self {
            output,
            duplication: None,
            cursor,
            pointer: None,
            pointer_moved: false,
            desktop: None,
            combined: None,
            failures: 0,
        };
        input.connect(gpu)?;
        Ok(input)
    }

    fn connect(&mut self, gpu: &Gpu) -> Result<()> {
        // SAFETY: valid interfaces of the same adapter.
        match unsafe { self.output.DuplicateOutput(gpu.device()) } {
            Ok(duplication) => {
                self.duplication = Some(duplication);
                Ok(())
            }
            // Laptops with two graphics cards: Windows reports the display on the fast
            // card, although the other one drives it.
            Err(e) if e.code() == DXGI_ERROR_UNSUPPORTED => Err(Error::unsupported(
                "Desktop duplication does not work with the graphics card that Windows chose \
                 for Rift Studio. Use Windows Graphics Capture for this display.",
            )
            .with_detail(e.to_string())),
            Err(e) => Err(e).context("The display cannot be captured at the moment."),
        }
    }

    /// Fetches a waiting frame. Returns false when the connection was lost, which
    /// happens on resolution changes and when the secure desktop appears.
    fn fetch(&mut self, gpu: &Gpu) -> Result<bool> {
        let Some(duplication) = self.duplication.clone() else {
            return Ok(false);
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: both outputs are writable. The frame is released below.
        match unsafe { duplication.AcquireNextFrame(0, &mut info, &mut resource) } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(true),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        let result = self.process(gpu, &duplication, &info, resource);
        // SAFETY: the frame was acquired above.
        let _ = unsafe { duplication.ReleaseFrame() };
        result.map(|()| true)
    }

    fn process(
        &mut self,
        gpu: &Gpu,
        duplication: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        resource: Option<IDXGIResource>,
    ) -> Result<()> {
        // A zero time means that only the pointer changed.
        if info.LastPresentTime != 0
            && let Some(resource) = resource
        {
            let texture: ID3D11Texture2D = resource.cast()?;
            let mut desc = Default::default();
            // SAFETY: valid texture and writable description.
            unsafe { texture.GetDesc(&mut desc) };
            let size = Size::new(desc.Width, desc.Height);
            let copy = reuse(&mut self.desktop, gpu, size, TextureFormat::Bgra)?;
            // SAFETY: same size and format.
            unsafe { gpu.context().CopyResource(copy.raw(), &texture) };
        }
        if info.LastMouseUpdateTime != 0 {
            self.pointer_moved = true;
            if info.PointerShapeBufferSize > 0 {
                let position = self.pointer.as_ref().map_or((0, 0), |p| p.position);
                if let Some(shape) = read_shape(gpu, duplication, info.PointerShapeBufferSize)? {
                    self.pointer = Some(Pointer {
                        shape,
                        position,
                        visible: true,
                    });
                }
            }
            if let Some(p) = &mut self.pointer {
                p.visible = info.PointerPosition.Visible.as_bool();
                if p.visible {
                    p.position = (
                        info.PointerPosition.Position.x,
                        info.PointerPosition.Position.y,
                    );
                }
            }
        }
        Ok(())
    }
}

/// Reads the pointer image and converts it to premultiplied BGRA.
fn read_shape(
    gpu: &Gpu,
    duplication: &IDXGIOutputDuplication,
    len: u32,
) -> Result<Option<Texture>> {
    let mut data = vec![0u8; len as usize];
    let mut needed = 0;
    let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
    // SAFETY: the buffer has the length that is passed along.
    unsafe {
        duplication.GetFramePointerShape(len, data.as_mut_ptr().cast(), &mut needed, &mut info)?;
    }
    let kind = DXGI_OUTDUPL_POINTER_SHAPE_TYPE(info.Type as i32);
    let Some((size, pixels)) = decode_shape(kind, info.Width, info.Height, info.Pitch, &data)
    else {
        return Ok(None);
    };
    let stride = size.width as usize * 4;
    Texture::from_pixels(gpu, size, TextureFormat::Bgra, &pixels, stride).map(Some)
}

/// Converts the three pointer formats of Windows. Pixels that invert the screen
/// have no equivalent and become solid: black over nothing, like most players show
/// them.
fn decode_shape(
    kind: DXGI_OUTDUPL_POINTER_SHAPE_TYPE,
    width: u32,
    height: u32,
    pitch: u32,
    data: &[u8],
) -> Option<(Size, Vec<u8>)> {
    let (w, pitch) = (width as usize, pitch as usize);
    match kind {
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => {
            // An AND mask followed by an XOR mask of the same size.
            let h = height as usize / 2;
            if data.len() < pitch * h * 2 || pitch * 8 < w || w * h == 0 {
                return None;
            }
            let bit = |x: usize, y: usize| data[y * pitch + x / 8] >> (7 - x % 8) & 1;
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    out.extend(match (bit(x, y), bit(x, y + h)) {
                        (0, 0) | (1, 1) => [0, 0, 0, 255],
                        (0, _) => [255, 255, 255, 255],
                        _ => [0, 0, 0, 0],
                    });
                }
            }
            Some((Size::new(width, h as u32), out))
        }
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR | DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => {
            let h = height as usize;
            if w * h == 0 || pitch < w * 4 || data.len() < pitch * (h - 1) + w * 4 {
                return None;
            }
            let masked = kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR;
            let mut out = Vec::with_capacity(w * h * 4);
            for row in data.chunks(pitch).take(h) {
                for p in row[..w * 4].chunks_exact(4) {
                    let (color, a) = ([p[0], p[1], p[2]], p[3]);
                    if masked {
                        // Alpha 0 replaces the screen, 255 inverts it where color is set.
                        out.extend(match (a, color) {
                            (0, [b, g, r]) => [b, g, r, 255],
                            (_, [0, 0, 0]) => [0; 4],
                            _ => [0, 0, 0, 255],
                        });
                    } else {
                        let mul = |c: u8| (c as u16 * a as u16 / 255) as u8;
                        out.extend([mul(color[0]), mul(color[1]), mul(color[2]), a]);
                    }
                }
            }
            Some((Size::new(width, height), out))
        }
        _ => None,
    }
}

fn at(picture: Picture, x: f32, y: f32) -> Layer {
    let (w, h) = (picture.size.width as f32, picture.size.height as f32);
    Layer {
        placement: Placement {
            matrix: Affine2::scale(w, h).then(Affine2::translate(x, y)),
            source_rect: [0.0, 0.0, w, h],
            size: Vec2::new(w, h),
        },
        picture,
        filter: ScaleFilter::Point,
        opacity: 1.0,
    }
}

impl VideoInput for DuplicationInput {
    fn poll(&mut self, gpu: &Gpu, renderer: &Renderer) -> Result<Option<Picture>> {
        if self.duplication.is_none() {
            // Retried about twice per second at 60 FPS. Gives up after a while, which
            // makes the engine look for the display again.
            self.failures += 1;
            if self.failures.is_multiple_of(30) {
                match self.connect(gpu) {
                    Ok(()) => self.failures = 0,
                    Err(e) if self.failures > 600 => {
                        return Err(Error {
                            kind: ErrorKind::DeviceLost,
                            ..e
                        });
                    }
                    Err(_) => {}
                }
            }
        }
        if self.duplication.is_some() && !self.fetch(gpu)? {
            self.duplication = None;
        }
        let Some(desktop) = &self.desktop else {
            return Ok(None);
        };
        match &self.pointer {
            Some(p) if self.cursor && p.visible => {
                let target = reuse(&mut self.combined, gpu, desktop.size(), TextureFormat::Bgra)?;
                let (x, y) = (p.position.0 as f32, p.position.1 as f32);
                let layers = [
                    at(desktop.picture(true), 0.0, 0.0),
                    at(p.shape.picture(false), x, y),
                ];
                renderer.compose(gpu, target, [0.0, 0.0, 0.0, 1.0], &layers)?;
                Ok(Some(target.picture(true)))
            }
            _ => Ok(Some(desktop.picture(true))),
        }
    }

    fn status(&self) -> InputStatus {
        match (&self.duplication, &self.desktop) {
            (None, _) => InputStatus::Waiting {
                reason: "The display is not available.".into(),
            },
            (_, None) => InputStatus::Starting,
            _ => InputStatus::Live,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monochrome_pointers_have_two_masks() {
        // 8x1 pixels: AND mask, then XOR mask.
        let (size, px) = decode_shape(
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
            8,
            2,
            1,
            &[0b0011_0000, 0b0101_0000],
        )
        .unwrap();
        assert_eq!(size, Size::new(8, 1));
        assert_eq!(px[0..4], [0, 0, 0, 255], "black");
        assert_eq!(px[4..8], [255, 255, 255, 255], "white");
        assert_eq!(px[8..12], [0, 0, 0, 0], "transparent");
        assert_eq!(px[12..16], [0, 0, 0, 255], "inverted");
    }

    #[test]
    fn color_pointers_are_premultiplied() {
        let kind = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR;
        let (_, px) = decode_shape(kind, 1, 1, 4, &[255, 100, 0, 128]).unwrap();
        assert_eq!(px, [128, 50, 0, 128]);
    }

    #[test]
    fn truncated_data_is_ignored() {
        let color = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR;
        assert!(decode_shape(color, 32, 32, 128, &[0; 100]).is_none());
        assert!(decode_shape(color, 0, 0, 0, &[]).is_none());
        let mono = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME;
        assert!(decode_shape(mono, 32, 64, 4, &[0; 100]).is_none());
    }
}
