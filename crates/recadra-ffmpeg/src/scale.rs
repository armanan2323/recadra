//! Pixel format conversion on the CPU.

use core::ffi::c_int;
use std::ptr::{self, NonNull};

use recadra_core::{Error, Result, Size};

use crate::error::check;
use crate::ffi::types::*;
use crate::frame::{ColorRange, ColorSpace, PixelFormat, VideoFrame};
use crate::loader::{self, Ffmpeg};

/// Converts decoded frames to a format the compositor can upload.
pub struct Scaler {
    ctx: NonNull<SwsContext>,
    ff: &'static Ffmpeg,
    source: (c_int, Size),
    target: PixelFormat,
}

// SAFETY: exclusively owned, no thread affinity.
unsafe impl Send for Scaler {}

impl Scaler {
    pub fn new(source: &VideoFrame, target: PixelFormat) -> Result<Self> {
        let ff = loader::require()?;
        let size = source.size();
        let format = source.raw().format;
        let (w, h) = (size.width as c_int, size.height as c_int);
        // SAFETY: dimensions and formats come from a decoded frame. Null is handled.
        let ctx = unsafe {
            ff.scale.sws_getContext(
                w,
                h,
                AVPixelFormat(format),
                w,
                h,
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
            source: (format, size),
            target,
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
        let mut out = VideoFrame::new(self.target, source.size())?;
        let (src, height) = (source.raw(), source.size().height as c_int);
        let dst = out.raw_mut();
        // SAFETY: both frames have valid planes for their format and size, which
        // match the context.
        let ret = unsafe {
            self.ff.scale.sws_scale(
                self.ctx.as_ptr(),
                src.data.as_ptr().cast(),
                src.linesize.as_ptr(),
                0,
                height,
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
