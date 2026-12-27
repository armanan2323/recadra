//! Encoded packets.

use core::ffi::c_int;
use std::ptr::NonNull;

use recadra_core::Result;

use crate::TimeBase;
use crate::error::{check, out_of_memory};
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};

/// `AV_NOPTS_VALUE`: no timestamp.
pub(crate) const NO_PTS: i64 = i64::MIN;

/// Memory that a packet may waste.
const SPARE: usize = 4096;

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

    /// Moves the data into a buffer of its own size if the current one is much larger. Some
    /// encoders, such as Quick Sync, hand out megabytes for every packet, and hundreds of
    /// packets may wait for a disk or the network.
    pub(crate) fn compact(&mut self) -> Result<()> {
        // SAFETY: null, or a reference that this packet holds.
        let allocated = unsafe { self.raw().buf.as_ref() }.map_or(0, |b| b.size);
        let size = self.size();
        if allocated <= size + SPARE {
            return Ok(());
        }
        let mut small = Self::empty(self.time_base)?;
        // SAFETY: the packet is valid and blank. It receives a buffer of the given size.
        let ret = unsafe { self.ff.codec.av_new_packet(small.as_ptr(), size as c_int) };
        check(self.ff, ret, "There is not enough memory for the video.")?;
        let (from, to) = (self.raw_mut(), small.raw_mut());
        // SAFETY: both buffers hold `size` bytes, and the new one belongs to nobody else.
        unsafe { std::ptr::copy_nonoverlapping(from.data, to.data, size) };
        // The large buffer is released together with the other packet.
        std::mem::swap(&mut from.buf, &mut to.buf);
        std::mem::swap(&mut from.data, &mut to.data);
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SearchPaths, load};

    #[test]
    fn a_compact_packet_only_loses_the_unused_memory() {
        load(&SearchPaths::default()).unwrap();
        let mut packet = Packet::empty(TimeBase::new(1, 60)).unwrap();
        // SAFETY: the packet is valid and blank.
        let ret = unsafe { packet.ff.codec.av_new_packet(packet.as_ptr(), 3 << 20) };
        assert_eq!(ret, 0);
        // As an encoder does it: a large buffer with a little data at its beginning.
        let content: Vec<u8> = (0..10_000u32).map(|n| (n * 7) as u8).collect();
        let raw = packet.raw_mut();
        // SAFETY: the buffer is much larger.
        unsafe { std::ptr::copy_nonoverlapping(content.as_ptr(), raw.data, content.len()) };
        raw.size = content.len() as c_int;
        (raw.pts, raw.dts, raw.flags) = (120, 118, AV_PKT_FLAG_KEY as i32);
        let shared = packet.try_clone().unwrap();

        let allocated = |p: &Packet| {
            // SAFETY: both packets have a buffer.
            unsafe { (*p.raw().buf).size }
        };
        packet.compact().unwrap();
        assert!(allocated(&packet) < content.len() + SPARE);
        assert_eq!(packet.data(), content);
        assert_eq!((packet.pts(), packet.dts()), (Some(120), Some(118)));
        assert!(packet.is_key());
        // Whoever shares the data keeps it.
        assert_eq!(shared.data(), content);
        assert!(allocated(&shared) > 3 << 20);

        let before = packet.data().as_ptr();
        packet.compact().unwrap();
        assert_eq!(packet.data().as_ptr(), before, "nothing was left to do");
    }
}
