//! Safe access to FFmpeg.
//!
//! FFmpeg is loaded at run time instead of being linked. This has three effects:
//!
//! - The application builds without any FFmpeg development files.
//! - It starts even when FFmpeg is missing, and can explain how to fix that.
//! - Users can replace the DLLs, which is what the LGPL asks for.
//!
//! All `unsafe` code that touches FFmpeg lives in this crate. The public API is
//! safe: each wrapper owns its FFmpeg object and frees it on drop.

mod decoder;
mod encoder;
mod error;
mod ffi;
mod frame;
mod input;
mod loader;
mod log;
mod muxer;
mod packet;
pub mod quick_sync;
mod remux;
mod resample;
mod scale;

pub use decoder::{Decoded, MediaDecoder, MediaDecoderOptions, SoundChoice};
pub use encoder::{
    AudioEncoder, AudioEncoderParams, CodecParams, VideoEncoder, VideoEncoderParams, encoder_exists,
};
pub use frame::{ColorInfo, ColorRange, ColorSpace, PixelFormat, VideoFrame};
pub use input::{MediaInfo, PacketReader, StreamInfo, StreamKind, probe};
pub use loader::{Ffmpeg, FfmpegInfo, SearchPaths, load, loaded, require};
pub use log::{collect_errors, set_log_redactor};
pub use muxer::{Interrupt, Muxer, MuxerStream, container_supports};
pub use packet::Packet;
pub use remux::{RemuxProgress, remux, remux_part};
pub use scale::{Area, Scaler};

/// A time base as numerator and denominator, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeBase {
    pub num: i32,
    pub den: i32,
}

impl TimeBase {
    pub const NANOS: TimeBase = TimeBase {
        num: 1,
        den: 1_000_000_000,
    };

    pub const fn new(num: i32, den: i32) -> Self {
        Self { num, den }
    }

    /// Converts a value in this time base to nanoseconds.
    pub fn to_ns(self, value: i64) -> i64 {
        if self.den == 0 {
            return 0;
        }
        (value as i128 * self.num as i128 * 1_000_000_000 / self.den as i128) as i64
    }

    /// Converts nanoseconds to the nearest value in this time base.
    pub fn from_ns(self, ns: i64) -> i64 {
        let unit = self.num as i128 * 1_000_000_000;
        if unit == 0 {
            return 0;
        }
        (ns as i128 * self.den as i128 + unit / 2).div_euclid(unit) as i64
    }

    pub(crate) fn raw(self) -> ffi::types::AVRational {
        ffi::types::AVRational {
            num: self.num,
            den: self.den,
        }
    }
}
