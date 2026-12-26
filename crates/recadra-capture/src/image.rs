//! Still and animated pictures.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use recadra_core::{Context, Error, ErrorKind, Result, Size, Timestamp, now};
use recadra_video::{Gpu, Picture, Renderer, Texture, TextureFormat};

use crate::{InputStatus, VideoInput};

const MAX_SIDE: u32 = 16384;
/// Memory limit for decoding, which also protects against damaged files.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const MIN_DELAY_NS: i64 = 20_000_000;

struct Frame {
    /// Premultiplied BGRA.
    pixels: Vec<u8>,
    /// Time at which the next frame starts, relative to the start of the loop.
    ends_ns: i64,
}

pub struct ImageInput {
    size: Size,
    opaque: bool,
    frames: Vec<Frame>,
    texture: Option<Texture>,
    shown: usize,
    started: Option<Timestamp>,
}

fn explain(err: image::ImageError) -> Error {
    use image::ImageError::*;
    let (kind, message) = match &err {
        IoError(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (ErrorKind::NotFound, "The picture file was not found.")
        }
        IoError(_) => (ErrorKind::Io, "The picture file could not be read."),
        Unsupported(_) => (
            ErrorKind::Unsupported,
            "This picture format is not supported. Use PNG, JPEG, WebP, GIF, BMP or TIFF.",
        ),
        Limits(_) => (ErrorKind::Unsupported, "The picture is too large."),
        _ => (ErrorKind::Decoder, "The picture file is damaged."),
    };
    Error::new(kind, message).with_detail(err.to_string())
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_BYTES);
    limits
}

/// Converts RGBA with straight alpha to premultiplied BGRA. Returns whether every
/// pixel is opaque.
fn to_premultiplied_bgra(pixels: &mut [u8]) -> bool {
    let mut opaque = true;
    for p in pixels.chunks_exact_mut(4) {
        let a = p[3] as u32;
        let mul = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        opaque &= a == 255;
        (p[0], p[1], p[2]) = (mul(p[2]), mul(p[1]), mul(p[0]));
    }
    opaque
}

impl ImageInput {
    pub fn open(path: &Path) -> Result<Self> {
        if path.as_os_str().is_empty() {
            return Err(Error::invalid("Choose a picture file."));
        }
        let file = || {
            File::open(path)
                .map(BufReader::new)
                .context("The picture file was not found.")
        };
        let format = ImageReader::new(file()?)
            .with_guessed_format()
            .context("The picture file could not be read.")?
            .format();
        match format {
            Some(ImageFormat::Gif) => {
                let mut decoder = GifDecoder::new(file()?).map_err(explain)?;
                decoder.set_limits(limits()).map_err(explain)?;
                Self::animated(decoder)
            }
            Some(ImageFormat::WebP) => {
                let mut decoder = WebPDecoder::new(file()?).map_err(explain)?;
                decoder.set_limits(limits()).map_err(explain)?;
                if decoder.has_animation() {
                    Self::animated(decoder)
                } else {
                    Self::still(DynamicImage::from_decoder(decoder).map_err(explain)?)
                }
            }
            _ => {
                let mut reader = ImageReader::new(file()?)
                    .with_guessed_format()
                    .context("The picture file could not be read.")?;
                reader.limits(limits());
                let mut decoder = reader.into_decoder().map_err(explain)?;
                // Photos from phones are stored sideways with a note to rotate them.
                let orientation = decoder.orientation().map_err(explain)?;
                let mut picture = DynamicImage::from_decoder(decoder).map_err(explain)?;
                picture.apply_orientation(orientation);
                Self::still(picture)
            }
        }
    }

    fn still(picture: DynamicImage) -> Result<Self> {
        let picture = picture.into_rgba8();
        let size = Size::new(picture.width(), picture.height());
        let mut pixels = picture.into_raw();
        let opaque = to_premultiplied_bgra(&mut pixels);
        Self::new(size, opaque, vec![Frame { pixels, ends_ns: 0 }])
    }

    fn animated<'a>(decoder: impl AnimationDecoder<'a>) -> Result<Self> {
        let (mut frames, mut size, mut opaque) = (Vec::new(), Size::default(), true);
        let (mut time, mut bytes) = (0, 0u64);
        for frame in decoder.into_frames() {
            let frame = match frame {
                Ok(frame) => frame,
                // The complete frames before damage are still useful.
                Err(e) if frames.is_empty() => return Err(explain(e)),
                Err(_) => break,
            };
            let (num, den) = frame.delay().numer_denom_ms();
            let delay = num as i64 * 1_000_000 / den.max(1) as i64;
            // Browsers treat very short delays the same way.
            time += if delay < MIN_DELAY_NS {
                100_000_000
            } else {
                delay
            };
            let picture = frame.into_buffer();
            size = Size::new(picture.width(), picture.height());
            let mut pixels = picture.into_raw();
            bytes += pixels.len() as u64;
            if bytes > MAX_BYTES {
                return Err(Error::unsupported(
                    "The animation is too large. Convert it to a video and add a media source.",
                ));
            }
            opaque &= to_premultiplied_bgra(&mut pixels);
            frames.push(Frame {
                pixels,
                ends_ns: time,
            });
        }
        Self::new(size, opaque, frames)
    }

    fn new(size: Size, opaque: bool, frames: Vec<Frame>) -> Result<Self> {
        if frames.is_empty() || size.is_empty() {
            return Err(Error::new(ErrorKind::Decoder, "The picture file is empty."));
        }
        if size.width > MAX_SIDE || size.height > MAX_SIDE {
            return Err(Error::unsupported("The picture is too large."));
        }
        Ok(Self {
            size,
            opaque,
            frames,
            texture: None,
            shown: 0,
            started: None,
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Index of the frame at a time since the start.
    fn frame_at(&self, elapsed_ns: i64) -> usize {
        let total = self.frames.last().map_or(0, |f| f.ends_ns);
        if total <= 0 {
            return 0;
        }
        let at = elapsed_ns.rem_euclid(total);
        self.frames.partition_point(|f| f.ends_ns <= at)
    }
}

impl VideoInput for ImageInput {
    fn poll(&mut self, gpu: &Gpu, _: &Renderer) -> Result<Option<Picture>> {
        let time = now();
        let started = *self.started.get_or_insert(time);
        let index = self.frame_at(time - started);
        let stride = self.size.width as usize * 4;
        let pixels = &self.frames[index].pixels;
        match &self.texture {
            Some(texture) if index != self.shown => texture.update(gpu, pixels, stride)?,
            Some(_) => {}
            None => {
                self.texture = Some(Texture::from_pixels(
                    gpu,
                    self.size,
                    TextureFormat::Bgra,
                    pixels,
                    stride,
                )?);
                if self.frames.len() == 1 {
                    // Stills are never uploaded again. The memory can be returned.
                    self.frames[0].pixels = Vec::new();
                }
            }
        }
        self.shown = index;
        Ok(self.texture.as_ref().map(|t| t.picture(self.opaque)))
    }

    fn status(&self) -> InputStatus {
        InputStatus::Live
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Rgba, RgbaImage};

    #[test]
    fn stills_and_animations_are_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        RgbaImage::from_pixel(3, 2, Rgba([200, 100, 0, 128]))
            .save(&png)
            .unwrap();
        let still = ImageInput::open(&png).unwrap();
        assert_eq!((still.size, still.opaque), (Size::new(3, 2), false));
        assert_eq!(still.frames[0].pixels[..4], [0, 50, 100, 128]);

        // The content decides, not the extension.
        let odd = dir.path().join("b.jpg");
        std::fs::copy(&png, &odd).unwrap();
        assert!(ImageInput::open(&odd).is_ok());

        let gif = dir.path().join("c.gif");
        let mut encoder = image::codecs::gif::GifEncoder::new(std::fs::File::create(&gif).unwrap());
        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let delay = Delay::from_numer_denom_ms(200, 1);
            let picture = RgbaImage::from_pixel(4, 4, Rgba(color));
            encoder
                .encode_frame(image::Frame::from_parts(picture, 0, 0, delay))
                .unwrap();
        }
        drop(encoder);
        let moving = ImageInput::open(&gif).unwrap();
        assert_eq!(moving.frames.len(), 2);
        let ms = 1_000_000;
        assert_eq!(
            [0, 199, 200, 399, 400].map(|t| moving.frame_at(t * ms)),
            [0, 0, 1, 1, 0]
        );
    }

    #[test]
    fn problems_are_explained() {
        let dir = tempfile::tempdir().unwrap();
        let open = |p: &Path| ImageInput::open(p).err().unwrap();
        assert_eq!(open(&dir.path().join("none.png")).kind, ErrorKind::NotFound);
        let text = dir.path().join("a.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert!(matches!(
            open(&text).kind,
            ErrorKind::Decoder | ErrorKind::Unsupported
        ));
        assert_eq!(open(Path::new("")).kind, ErrorKind::InvalidInput);
    }
}
