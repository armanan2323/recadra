//! Pixel format conversion and scaling on the CPU.

use core::ffi::c_int;
use std::ptr::{self, NonNull};

use recadra_core::{Error, Result, Size};

use crate::error::check;
use crate::ffi::types::*;
use crate::frame::{ColorRange, ColorSpace, PixelFormat, VideoFrame};
use crate::loader::{self, Ffmpeg};

/// A part of a picture in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub size: Size,
}

impl Area {
    pub const fn whole(size: Size) -> Self {
        Self { x: 0, y: 0, size }
    }

    /// Pixels of most videos share their color with their neighbours, so a part has to
    /// begin at even numbers.
    fn is_inside(self, picture: Size) -> bool {
        let fits = |start: u32, length: u32, all: u32| {
            start.is_multiple_of(2) && start.checked_add(length).is_some_and(|end| end <= all)
        };
        !self.size.is_empty()
            && fits(self.x, self.size.width, picture.width)
            && fits(self.y, self.size.height, picture.height)
    }
}

/// Converts pictures to a format the compositor or an encoder can use, and can cut out a
/// part and change its size on the way.
pub struct Scaler {
    ctx: NonNull<SwsContext>,
    ff: &'static Ffmpeg,
    source: (c_int, Size),
    from: Area,
    target: PixelFormat,
    size: Size,
}

// SAFETY: exclusively owned, no thread affinity.
unsafe impl Send for Scaler {}

impl Scaler {
    /// For whole pictures that keep their size.
    pub fn new(source: &VideoFrame, target: PixelFormat) -> Result<Self> {
        let size = source.size();
        Self::resizing(source, Area::whole(size), target, size)
    }

    /// Brings a part of pictures like `source` to another size.
    pub fn resizing(
        source: &VideoFrame,
        from: Area,
        target: PixelFormat,
        size: Size,
    ) -> Result<Self> {
        let ff = loader::require()?;
        let format = source.raw().format;
        let cuts = from != Area::whole(source.size());
        if !from.is_inside(source.size()) || size.is_empty() {
            return Err(Error::invalid("This part is not inside the picture."));
        }
        if cuts && !matches!(source.format(), Some(PixelFormat::Nv12 | PixelFormat::Bgra)) {
            return Err(Error::internal("Parts are only cut out of NV12 and BGRA."));
        }
        // SAFETY: dimensions and formats come from a decoded frame. Null is handled.
        let ctx = unsafe {
            ff.scale.sws_getContext(
                from.size.width as c_int,
                from.size.height as c_int,
                AVPixelFormat(format),
                size.width as c_int,
                size.height as c_int,
                target.raw(),
                SwsFlags::SWS_BICUBIC.0 | SwsFlags::SWS_ACCURATE_RND.0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        let ctx = NonNull::new(ctx).ok_or_else(|| {
            Error::unsupported("This video uses a pixel format that cannot be displayed.")
        })?;
        let color = source.color();
        let matrix = match color.space {
            ColorSpace::Bt709 => SWS_CS_ITU709,
            ColorSpace::Bt601 => SWS_CS_ITU601,
            ColorSpace::Bt2020 => SWS_CS_BT2020,
        } as c_int;
        let source_full = c_int::from(color.range == ColorRange::Full);
        // RGB output is always full range. YUV output keeps the source range.
        let target_full = if target == PixelFormat::Bgra {
            1
        } else {
            source_full
        };
        const UNITY: c_int = 1 << 16;
        // SAFETY: the coefficient tables are static. An unsupported combination is
        // reported by the return value and leaves the defaults, which is acceptable.
        unsafe {
            let table = ff.scale.sws_getCoefficients(matrix);
            ff.scale.sws_setColorspaceDetails(
                ctx.as_ptr(),
                table,
                source_full,
                table,
                target_full,
                0,
                UNITY,
                UNITY,
            );
        }
        Ok(Self {
            ctx,
            ff,
            source: (format, source.size()),
            from,
            target,
            size,
        })
    }

    /// True when this converter was created for frames like `frame`.
    pub fn matches(&self, frame: &VideoFrame) -> bool {
        self.source == (frame.raw().format, frame.size())
    }

    pub fn convert(&mut self, source: &VideoFrame) -> Result<VideoFrame> {
        if !self.matches(source) {
            return Err(Error::internal(
                "The converter was created for a different format.",
            ));
        }
        let mut out = VideoFrame::new(self.target, self.size)?;
        let src = source.raw();
        let mut planes = src.data;
        if self.from != Area::whole(source.size()) {
            let (x, y) = (self.from.x as isize, self.from.y as isize);
            let stride = |plane: usize| src.linesize[plane] as isize;
            // NV12 stores the two colors of two pixels side by side in a second plane with
            // half as many rows. BGRA has four bytes for every pixel in one plane.
            let offsets: &[isize] = if source.format() == Some(PixelFormat::Nv12) {
                &[y * stride(0) + x, y / 2 * stride(1) + x]
            } else {
                &[y * stride(0) + 4 * x]
            };
            for (plane, offset) in planes.iter_mut().zip(offsets) {
                // SAFETY: `new` has checked that the part lies inside of pictures with this
                // size and format, so the first pixel does, too.
                *plane = unsafe { plane.offset(*offset) };
            }
        }
        let dst = out.raw_mut();
        // SAFETY: both frames have valid planes for their format and size, which match the
        // context. A part ends inside of the picture.
        let ret = unsafe {
            self.ff.scale.sws_scale(
                self.ctx.as_ptr(),
                planes.as_ptr().cast(),
                src.linesize.as_ptr(),
                0,
                self.from.size.height as c_int,
                dst.data.as_ptr(),
                dst.linesize.as_ptr(),
            )
        };
        check(self.ff, ret, "A video frame could not be converted.")?;
        out.set_color(source.color());
        out.set_pts(source.pts());
        Ok(out)
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: owned context, freed once.
        unsafe { self.ff.scale.sws_freeContext(self.ctx.as_ptr()) };
    }
}
