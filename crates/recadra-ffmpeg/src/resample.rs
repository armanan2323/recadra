//! Conversion of decoded audio to planar float at the mixer's sample rate.

use core::ffi::c_int;
use std::ptr::{self, NonNull};

use recadra_core::Result;

use crate::error::{check, out_of_memory};
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};

/// Converts sample rate, channel layout and sample format.
pub struct AudioConverter {
    ctx: NonNull<SwrContext>,
    ff: &'static Ffmpeg,
    channels: usize,
}

// SAFETY: exclusively owned, no thread affinity.
unsafe impl Send for AudioConverter {}

impl AudioConverter {
    pub(crate) fn new(source: &AVFrame, out_rate: u32, out_channels: u32) -> Result<Self> {
        let ff = loader::require()?;
        // SAFETY: AVChannelLayout is valid when zeroed, and is initialised before
        // use. `source` is a decoded frame with a valid layout. The converter
        // copies both layouts.
        let raw = unsafe {
            let mut out_layout: AVChannelLayout = std::mem::zeroed();
            ff.util
                .av_channel_layout_default(&mut out_layout, out_channels as c_int);
            let mut in_layout: AVChannelLayout = std::mem::zeroed();
            if source.ch_layout.order == AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
                // The file does not say which speaker is which. Use the usual order.
                ff.util
                    .av_channel_layout_default(&mut in_layout, source.ch_layout.nb_channels);
            } else {
                let ret = ff
                    .util
                    .av_channel_layout_copy(&mut in_layout, &source.ch_layout);
                check(ff, ret, "The audio channel layout is not supported.")?;
            }
            let mut raw = ptr::null_mut();
            let ret = ff.resample.swr_alloc_set_opts2(
                &mut raw,
                &out_layout,
                AVSampleFormat::AV_SAMPLE_FMT_FLTP,
                out_rate as c_int,
                &in_layout,
                AVSampleFormat(source.format),
                source.sample_rate,
                0,
                ptr::null_mut(),
            );
            ff.util.av_channel_layout_uninit(&mut in_layout);
            check(ff, ret, "The audio format is not supported.")?;
            raw
        };
        let ctx = NonNull::new(raw).ok_or_else(|| out_of_memory("audio conversion"))?;
        let this = Self {
            ctx,
            ff,
            channels: out_channels as usize,
        };
        // SAFETY: the context is fully configured.
        let ret = unsafe { ff.resample.swr_init(ctx.as_ptr()) };
        check(ff, ret, "The audio format is not supported.")?;
        Ok(this)
    }

    /// Converts one decoded block. Returns one vector per channel.
    pub(crate) fn convert(&mut self, source: &AVFrame) -> Result<Vec<Vec<f32>>> {
        let ff = self.ff;
        // SAFETY: the context is initialised.
        let capacity = unsafe {
            ff.resample
                .swr_get_out_samples(self.ctx.as_ptr(), source.nb_samples)
        };
        let capacity = check(ff, capacity, "Audio conversion failed.")? as usize;
        let mut planes = vec![vec![0f32; capacity]; self.channels];
        let mut pointers: Vec<*mut u8> = planes.iter_mut().map(|p| p.as_mut_ptr().cast()).collect();
        // SAFETY: every output plane has room for `capacity` samples. The input
        // pointers and sample count come from a valid decoded frame.
        let written = unsafe {
            ff.resample.swr_convert(
                self.ctx.as_ptr(),
                pointers.as_mut_ptr(),
                capacity as c_int,
                source.extended_data.cast_const().cast(),
                source.nb_samples,
            )
        };
        let written = check(ff, written, "Audio conversion failed.")? as usize;
        for plane in &mut planes {
            plane.truncate(written);
        }
        Ok(planes)
    }
}

impl Drop for AudioConverter {
    fn drop(&mut self) {
        let mut raw = self.ctx.as_ptr();
        // SAFETY: owned context, freed once.
        unsafe { self.ff.resample.swr_free(&mut raw) };
    }
}
