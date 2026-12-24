//! Raw video frames.

use core::ffi::c_int;
use std::ptr::NonNull;

use rift_core::{Error, Result, Size};

use crate::error::{check, out_of_memory};
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};

/// Pixel formats Rift Studio produces or consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    Nv12,
    P010,
    Yuv420p,
    Bgra,
}

impl PixelFormat {
    pub(crate) fn raw(self) -> AVPixelFormat {
        match self {
            PixelFormat::Nv12 => AVPixelFormat::AV_PIX_FMT_NV12,
            PixelFormat::P010 => AVPixelFormat::AV_PIX_FMT_P010LE,
            PixelFormat::Yuv420p => AVPixelFormat::AV_PIX_FMT_YUV420P,
            PixelFormat::Bgra => AVPixelFormat::AV_PIX_FMT_BGRA,
        }
    }

    pub(crate) fn from_raw(value: c_int) -> Option<Self> {
        [Self::Nv12, Self::P010, Self::Yuv420p, Self::Bgra]
            .into_iter()
            .find(|f| f.raw().0 == value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorSpace {
    #[default]
    Bt709,
    Bt601,
    Bt2020,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorRange {
    #[default]
    Limited,
    Full,
}

/// Colorimetry attached to frames and streams so that players decode correctly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ColorInfo {
    pub space: ColorSpace,
    pub range: ColorRange,
}

pub(crate) struct RawColor {
    pub space: AVColorSpace,
    pub primaries: AVColorPrimaries,
    pub trc: AVColorTransferCharacteristic,
    pub range: AVColorRange,
}

impl ColorInfo {
    pub(crate) fn raw(self) -> RawColor {
        let (space, primaries, trc) = match self.space {
            ColorSpace::Bt709 => (
                AVColorSpace::AVCOL_SPC_BT709,
                AVColorPrimaries::AVCOL_PRI_BT709,
                AVColorTransferCharacteristic::AVCOL_TRC_BT709,
            ),
            ColorSpace::Bt601 => (
                AVColorSpace::AVCOL_SPC_SMPTE170M,
                AVColorPrimaries::AVCOL_PRI_SMPTE170M,
                AVColorTransferCharacteristic::AVCOL_TRC_SMPTE170M,
            ),
            ColorSpace::Bt2020 => (
                AVColorSpace::AVCOL_SPC_BT2020_NCL,
                AVColorPrimaries::AVCOL_PRI_BT2020,
                AVColorTransferCharacteristic::AVCOL_TRC_BT2020_10,
            ),
        };
        let range = match self.range {
            ColorRange::Limited => AVColorRange::AVCOL_RANGE_MPEG,
            ColorRange::Full => AVColorRange::AVCOL_RANGE_JPEG,
        };
        RawColor {
            space,
            primaries,
            trc,
            range,
        }
    }
}

/// An owned, reference-counted FFmpeg video frame.
pub struct VideoFrame {
    raw: NonNull<AVFrame>,
    ff: &'static Ffmpeg,
}

// SAFETY: an AVFrame has no thread affinity. `VideoFrame` owns it exclusively, and
// the underlying buffers use atomic reference counts.
unsafe impl Send for VideoFrame {}

impl VideoFrame {
    /// A frame without pixel storage, to be filled by FFmpeg.
    pub fn empty() -> Result<Self> {
        let ff = loader::require()?;
        // SAFETY: no preconditions. Null is handled.
        let raw = unsafe { ff.util.av_frame_alloc() };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("a video frame"))?;
        Ok(Self { raw, ff })
    }

    /// Allocates a frame in system memory.
    pub fn new(format: PixelFormat, size: Size) -> Result<Self> {
        if size.is_empty() {
            return Err(Error::invalid("A video frame cannot have a size of zero."));
        }
        let mut frame = Self::empty()?;
        let raw = frame.raw_mut();
        raw.format = format.raw().0;
        raw.width = size.width as c_int;
        raw.height = size.height as c_int;
        // SAFETY: format and dimensions are set, which is all this call requires.
        let ret = unsafe { frame.ff.util.av_frame_get_buffer(frame.raw.as_ptr(), 0) };
        check(frame.ff, ret, "Could not allocate a video frame.")?;
        Ok(frame)
    }

    pub(crate) fn as_ptr(&self) -> *mut AVFrame {
        self.raw.as_ptr()
    }

    pub(crate) fn raw(&self) -> &AVFrame {
        // SAFETY: `raw` is valid for the lifetime of `self`.
        unsafe { self.raw.as_ref() }
    }

    pub(crate) fn raw_mut(&mut self) -> &mut AVFrame {
        // SAFETY: `raw` is valid and `&mut self` guarantees exclusive access.
        unsafe { self.raw.as_mut() }
    }

    pub fn size(&self) -> Size {
        let f = self.raw();
        Size::new(f.width.max(0) as u32, f.height.max(0) as u32)
    }

    /// The format, or `None` for formats Rift Studio does not handle directly.
    pub fn format(&self) -> Option<PixelFormat> {
        PixelFormat::from_raw(self.raw().format)
    }

    /// Bytes per row, which can be larger than the visible width.
    pub fn stride(&self, plane: usize) -> usize {
        self.raw().linesize.get(plane).copied().unwrap_or(0).max(0) as usize
    }

    fn rows(&self, plane: usize) -> usize {
        let height = self.raw().height.max(0) as usize;
        match (self.format(), plane) {
            (Some(PixelFormat::Nv12 | PixelFormat::P010), 1)
            | (Some(PixelFormat::Yuv420p), 1 | 2) => height.div_ceil(2),
            (_, 0) => height,
            _ => 0,
        }
    }

    fn plane_len(&self, plane: usize) -> Option<usize> {
        let data = *self.raw().data.get(plane)?;
        if data.is_null() {
            return None;
        }
        // Negative strides mean the image is stored bottom-up.
        let stride = usize::try_from(self.raw().linesize[plane]).ok()?;
        let len = stride * self.rows(plane);
        (len > 0).then_some(len)
    }

    /// Pixel data of one plane, or `None` when it is not directly accessible.
    pub fn plane(&self, plane: usize) -> Option<&[u8]> {
        let len = self.plane_len(plane)?;
        // SAFETY: FFmpeg guarantees `linesize * rows` readable bytes per plane, and
        // the slice borrows `self`, which keeps the buffer alive.
        Some(unsafe { std::slice::from_raw_parts(self.raw().data[plane], len) })
    }

    /// Writable pixel data of one plane. Fails when the buffer is shared with an
    /// encoder, because writing would corrupt a frame that is still in use.
    pub fn plane_mut(&mut self, plane: usize) -> Option<&mut [u8]> {
        if !self.is_writable() {
            return None;
        }
        let len = self.plane_len(plane)?;
        // SAFETY: as for `plane`, and the buffer is not shared (checked above).
        Some(unsafe { std::slice::from_raw_parts_mut(self.raw().data[plane], len) })
    }

    /// True when no encoder or other frame still references the pixel buffer.
    pub fn is_writable(&self) -> bool {
        // SAFETY: the frame is valid. The call only reads reference counts.
        unsafe { self.ff.util.av_frame_is_writable(self.raw.as_ptr()) > 0 }
    }

    /// Another frame that uses the same pixels, with its own timestamp. As long as both
    /// exist, neither can be written.
    pub fn share(&self) -> Result<Self> {
        // SAFETY: the frame is valid. The clone holds its own references. Null is handled.
        let raw = unsafe { self.ff.util.av_frame_clone(self.raw.as_ptr()) };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("a video frame"))?;
        Ok(Self { raw, ff: self.ff })
    }

    pub fn pts(&self) -> i64 {
        self.raw().pts
    }

    pub fn set_pts(&mut self, pts: i64) {
        self.raw_mut().pts = pts;
    }

    /// Asks the encoder to make this frame a keyframe.
    pub fn set_keyframe(&mut self, keyframe: bool) {
        self.raw_mut().pict_type = if keyframe {
            AVPictureType::AV_PICTURE_TYPE_I
        } else {
            AVPictureType::AV_PICTURE_TYPE_NONE
        };
    }

    pub fn set_color(&mut self, color: ColorInfo) {
        let c = color.raw();
        let f = self.raw_mut();
        f.colorspace = c.space;
        f.color_primaries = c.primaries;
        f.color_trc = c.trc;
        f.color_range = c.range;
    }

    /// Color space of a decoded frame. Unspecified video is treated the way
    /// players treat it: BT.601 for standard definition, BT.709 otherwise.
    pub fn color(&self) -> ColorInfo {
        let f = self.raw();
        let space = match f.colorspace {
            AVColorSpace::AVCOL_SPC_BT709 => ColorSpace::Bt709,
            AVColorSpace::AVCOL_SPC_BT470BG
            | AVColorSpace::AVCOL_SPC_SMPTE170M
            | AVColorSpace::AVCOL_SPC_FCC => ColorSpace::Bt601,
            AVColorSpace::AVCOL_SPC_BT2020_NCL | AVColorSpace::AVCOL_SPC_BT2020_CL => {
                ColorSpace::Bt2020
            }
            _ if f.height < 720 => ColorSpace::Bt601,
            _ => ColorSpace::Bt709,
        };
        let range = if f.color_range == AVColorRange::AVCOL_RANGE_JPEG {
            ColorRange::Full
        } else {
            ColorRange::Limited
        };
        ColorInfo { space, range }
    }
}

impl Drop for VideoFrame {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: `raw` came from `av_frame_alloc` and is freed exactly once.
        unsafe { self.ff.util.av_frame_free(&mut raw) };
    }
}
