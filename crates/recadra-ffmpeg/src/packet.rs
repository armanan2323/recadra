//! Encoded packets.

use std::ptr::NonNull;

use recadra_core::Result;

use crate::TimeBase;
use crate::error::out_of_memory;
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};

/// `AV_NOPTS_VALUE`: no timestamp.
pub(crate) const NO_PTS: i64 = i64::MIN;

/// An owned packet. Cloning shares the data through a reference count.
pub struct Packet {
    raw: NonNull<AVPacket>,
    ff: &'static Ffmpeg,
    time_base: TimeBase,
}

// SAFETY: an AVPacket has no thread affinity and its buffer is atomically counted.
unsafe impl Send for Packet {}

impl Packet {
    pub(crate) fn empty(time_base: TimeBase) -> Result<Self> {
        let ff = loader::require()?;
        // SAFETY: no preconditions. Null is handled.
        let raw = unsafe { ff.codec.av_packet_alloc() };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("a packet"))?;
        Ok(Self { raw, ff, time_base })
    }

    pub(crate) fn as_ptr(&self) -> *mut AVPacket {
        self.raw.as_ptr()
    }

    fn raw(&self) -> &AVPacket {
        // SAFETY: `raw` is valid for the lifetime of `self`.
        unsafe { self.raw.as_ref() }
    }

    fn raw_mut(&mut self) -> &mut AVPacket {
        // SAFETY: `raw` is valid and access is exclusive.
        unsafe { self.raw.as_mut() }
    }

    /// A second handle to the same data with independent timestamps.
    pub fn try_clone(&self) -> Result<Self> {
        // SAFETY: the source packet is valid. The clone holds its own reference.
        let raw = unsafe { self.ff.codec.av_packet_clone(self.raw.as_ptr()) };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("a packet"))?;
        Ok(Self {
            raw,
            ff: self.ff,
            time_base: self.time_base,
        })
    }

    pub fn time_base(&self) -> TimeBase {
        self.time_base
    }

    pub(crate) fn set_time_base(&mut self, tb: TimeBase) {
        self.time_base = tb;
    }

    pub fn is_key(&self) -> bool {
        self.raw().flags & AV_PKT_FLAG_KEY as i32 != 0
    }

    /// True for frames that no other frame refers to, so dropping is harmless.
    pub fn is_disposable(&self) -> bool {
        self.raw().flags & AV_PKT_FLAG_DISPOSABLE as i32 != 0
    }

    pub fn size(&self) -> usize {
        self.raw().size.max(0) as usize
    }

    pub fn stream_index(&self) -> i32 {
        self.raw().stream_index
    }

    pub fn pts(&self) -> Option<i64> {
        Some(self.raw().pts).filter(|v| *v != NO_PTS)
    }

    pub fn dts(&self) -> Option<i64> {
        Some(self.raw().dts).filter(|v| *v != NO_PTS)
    }

    pub fn pts_ns(&self) -> Option<i64> {
        self.pts().map(|v| self.time_base.to_ns(v))
    }

    /// Decode time, falling back to presentation time.
    pub fn dts_ns(&self) -> Option<i64> {
        self.dts().or(self.pts()).map(|v| self.time_base.to_ns(v))
    }

    pub fn duration(&self) -> i64 {
        self.raw().duration
    }

    pub fn set_duration(&mut self, duration: i64) {
        self.raw_mut().duration = duration;
    }

    /// Moves the packet on the timeline by `delta`, in its own time base.
    pub fn shift(&mut self, delta: i64) {
        self.map_times(|time| time + delta);
    }

    /// Changes the decoding and the display time, if the packet has them.
    pub(crate) fn map_times(&mut self, change: impl Fn(i64) -> i64) {
        let raw = self.raw_mut();
        for time in [&mut raw.pts, &mut raw.dts] {
            if *time != NO_PTS {
                *time = change(*time);
            }
        }
    }

    pub fn data(&self) -> &[u8] {
        let raw = self.raw();
        if raw.data.is_null() || raw.size <= 0 {
            return &[];
        }
        // SAFETY: FFmpeg guarantees `size` readable bytes at `data`.
        unsafe { std::slice::from_raw_parts(raw.data, raw.size as usize) }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: allocated by `av_packet_alloc` or `av_packet_clone`, freed once.
        unsafe { self.ff.codec.av_packet_free(&mut raw) };
    }
}
