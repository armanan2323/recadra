//! Video and audio encoders.

use core::ffi::c_int;
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::ptr::{self, NonNull};

use recadra_core::{Error, ErrorKind, FrameRate, Result, Size};

use crate::TimeBase;
use crate::error::{self, AVERROR_EAGAIN, AVERROR_EOF, check, out_of_memory};
use crate::ffi::types::*;
use crate::frame::{ColorInfo, PixelFormat, VideoFrame};
use crate::loader::{self, Ffmpeg};
use crate::packet::Packet;
use crate::quick_sync::{self, Connection};

/// A dictionary of string options that is freed on drop.
pub(crate) struct Dict {
    pub raw: *mut AVDictionary,
    ff: &'static Ffmpeg,
}

impl Dict {
    pub fn new(ff: &'static Ffmpeg, entries: &[(String, String)]) -> Result<Self> {
        let mut dict = Dict {
            raw: ptr::null_mut(),
            ff,
        };
        for (key, value) in entries {
            let key = cstring(key)?;
            let value = cstring(value)?;
            // SAFETY: both strings are terminated and copied by the callee.
            let ret = unsafe {
                ff.util
                    .av_dict_set(&mut dict.raw, key.as_ptr(), value.as_ptr(), 0)
            };
            check(ff, ret, "Could not set an FFmpeg option.")?;
        }
        Ok(dict)
    }

    /// Keys that the callee did not recognise and left in the dictionary.
    pub fn leftover_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        let mut entry: *const AVDictionaryEntry = ptr::null();
        loop {
            // SAFETY: iterating with the previous entry is the documented protocol.
            entry = unsafe { self.ff.util.av_dict_iterate(self.raw, entry) };
            if entry.is_null() {
                return keys;
            }
            // SAFETY: a non-null entry has a valid, terminated key.
            let key = unsafe { CStr::from_ptr((*entry).key) };
            keys.push(key.to_string_lossy().into_owned());
        }
    }
}

impl Drop for Dict {
    fn drop(&mut self) {
        // SAFETY: `raw` is null or owned by this value. Both are accepted.
        unsafe { self.ff.util.av_dict_free(&mut self.raw) };
    }
}

pub(crate) fn cstring(text: &str) -> Result<CString> {
    CString::new(text).map_err(|_| Error::invalid("Text must not contain a null character."))
}

/// True when the loaded FFmpeg build contains an encoder with this name. This says
/// nothing about whether the hardware for it is present.
pub fn encoder_exists(name: &str) -> bool {
    let (Some(ff), Ok(name)) = (loader::loaded(), CString::new(name)) else {
        return false;
    };
    // SAFETY: `name` is a valid terminated string.
    !unsafe { ff.codec.avcodec_find_encoder_by_name(name.as_ptr()) }.is_null()
}

/// Stream parameters produced by an encoder, used to set up a muxer.
pub struct CodecParams {
    raw: NonNull<AVCodecParameters>,
    ff: &'static Ffmpeg,
    pub time_base: TimeBase,
    pub frame_rate: Option<FrameRate>,
}

// SAFETY: plain data owned by this value.
unsafe impl Send for CodecParams {}
// SAFETY: there is no interior mutability behind a shared reference.
unsafe impl Sync for CodecParams {}

impl CodecParams {
    fn from_context(
        ff: &'static Ffmpeg,
        ctx: *const AVCodecContext,
        time_base: TimeBase,
        frame_rate: Option<FrameRate>,
    ) -> Result<Self> {
        let mut params = Self::blank(ff, time_base)?;
        params.frame_rate = frame_rate;
        // SAFETY: both pointers are valid, and the context has been opened.
        let ret = unsafe {
            ff.codec
                .avcodec_parameters_from_context(params.as_mut_ptr(), ctx)
        };
        check(ff, ret, "Could not read the encoder parameters.")?;
        Ok(params)
    }

    pub(crate) fn blank(ff: &'static Ffmpeg, time_base: TimeBase) -> Result<Self> {
        // SAFETY: no preconditions. Null is handled.
        let raw = unsafe { ff.codec.avcodec_parameters_alloc() };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("codec parameters"))?;
        Ok(Self {
            raw,
            ff,
            time_base,
            frame_rate: None,
        })
    }

    pub(crate) fn as_ptr(&self) -> *const AVCodecParameters {
        self.raw.as_ptr()
    }

    pub(crate) fn as_mut_ptr(&self) -> *mut AVCodecParameters {
        self.raw.as_ptr()
    }

    pub fn is_video(&self) -> bool {
        // SAFETY: `raw` is valid for the lifetime of `self`.
        unsafe { self.raw.as_ref() }.codec_type == AVMediaType::AVMEDIA_TYPE_VIDEO
    }

    /// Length of the sound that encoders put before the real one, in nanoseconds. Players
    /// leave it out.
    pub fn padding_ns(&self) -> i64 {
        // SAFETY: `raw` is valid for the lifetime of `self`.
        let raw = unsafe { self.raw.as_ref() };
        if raw.sample_rate <= 0 {
            return 0;
        }
        TimeBase::new(1, raw.sample_rate).to_ns(raw.initial_padding.into())
    }

    /// FFmpeg's short codec name, such as "h264".
    pub fn codec_name(&self) -> String {
        // SAFETY: the function returns a static string for every id.
        unsafe {
            CStr::from_ptr(self.ff.codec.avcodec_get_name(self.raw.as_ref().codec_id))
                .to_string_lossy()
                .into_owned()
        }
    }
}

impl Drop for CodecParams {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: allocated by `avcodec_parameters_alloc` and freed once.
        unsafe { self.ff.codec.avcodec_parameters_free(&mut raw) };
    }
}

/// Owns an `AVCodecContext`.
pub(crate) struct CodecContext {
    pub raw: NonNull<AVCodecContext>,
    pub ff: &'static Ffmpeg,
}

// SAFETY: a codec context may be used from any thread as long as calls do not
// overlap. Exclusive ownership guarantees that.
unsafe impl Send for CodecContext {}

impl CodecContext {
    pub fn alloc(ff: &'static Ffmpeg, codec: *const AVCodec) -> Result<Self> {
        // SAFETY: `codec` is a valid static codec descriptor.
        let raw = unsafe { ff.codec.avcodec_alloc_context3(codec) };
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("a codec"))?;
        Ok(Self { raw, ff })
    }

    pub fn as_ptr(&self) -> *mut AVCodecContext {
        self.raw.as_ptr()
    }

    pub fn get(&self) -> &AVCodecContext {
        // SAFETY: valid for the lifetime of `self`.
        unsafe { self.raw.as_ref() }
    }

    pub fn get_mut(&mut self) -> &mut AVCodecContext {
        // SAFETY: valid, and access is exclusive.
        unsafe { self.raw.as_mut() }
    }

    fn receive(&mut self, time_base: TimeBase) -> Result<Option<Packet>> {
        let packet = Packet::empty(time_base)?;
        // SAFETY: the context is open and the packet is valid and blank.
        let ret = unsafe {
            self.ff
                .codec
                .avcodec_receive_packet(self.raw.as_ptr(), packet.as_ptr())
        };
        match ret {
            AVERROR_EAGAIN | AVERROR_EOF => Ok(None),
            ret if ret < 0 => Err(encode_error(self.ff, ret)),
            _ => Ok(Some(packet)),
        }
    }
}

impl Drop for CodecContext {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: allocated by `avcodec_alloc_context3` and freed once.
        unsafe { self.ff.codec.avcodec_free_context(&mut raw) };
    }
}

fn encode_error(ff: &Ffmpeg, code: c_int) -> Error {
    let mut err = error::make(ff, code, "The encoder reported an error.");
    err.kind = ErrorKind::Encoder;
    err
}

fn open_error(ff: &Ffmpeg, code: c_int, name: &str) -> Error {
    let mut err = error::make(
        ff,
        code,
        &format!("The encoder \"{name}\" could not start."),
    );
    err.kind = ErrorKind::Encoder;
    err
}

fn find_encoder(ff: &'static Ffmpeg, name: &str) -> Result<*const AVCodec> {
    let c_name = cstring(name)?;
    // SAFETY: `c_name` is a valid terminated string.
    let codec = unsafe { ff.codec.avcodec_find_encoder_by_name(c_name.as_ptr()) };
    if codec.is_null() {
        return Err(Error::unsupported(format!(
            "This FFmpeg build does not include the encoder \"{name}\"."
        )));
    }
    Ok(codec)
}

/// Everything needed to open a video encoder.
#[derive(Debug, Clone)]
pub struct VideoEncoderParams {
    /// FFmpeg encoder name, such as "h264_nvenc".
    pub codec: String,
    pub size: Size,
    pub fps: FrameRate,
    pub pixel_format: PixelFormat,
    pub color: ColorInfo,
    /// Target bit rate in bits per second. `None` leaves it to quality options.
    pub bit_rate: Option<u64>,
    pub max_rate: Option<u64>,
    pub buffer_size: Option<u64>,
    /// Distance between keyframes, in frames.
    pub gop: u32,
    pub b_frames: Option<u32>,
    pub global_quality: Option<i32>,
    /// Encoder-specific options. Unknown keys are reported as an error.
    pub options: Vec<(String, String)>,
    /// Place codec headers in the container instead of in the stream.
    pub global_header: bool,
}

/// Translates between the times of pictures and the numbers that an encoder sees.
///
/// Encoders expect evenly spaced pictures. Intel Quick Sync, for example, subtracts a fixed
/// distance from the display time to get the decoding time, which goes backwards when a
/// picture is missing. Every encoder therefore counts pictures without gaps, and the real
/// times are put back afterwards. This keeps the order: a picture is still decoded before
/// it is shown, and after the one before it.
#[derive(Default)]
struct Timeline {
    /// Times of the latest pictures. The first one has the number `first`.
    times: VecDeque<i64>,
    first: i64,
}

impl Timeline {
    /// More pictures than any encoder holds back.
    const LIMIT: usize = 1024;

    /// Remembers the time of the next picture and returns its number.
    fn push(&mut self, time: i64) -> i64 {
        self.times.push_back(time);
        if self.times.len() > Self::LIMIT {
            self.times.pop_front();
            self.first += 1;
        }
        self.first + self.times.len() as i64 - 1
    }

    /// Time that belongs to a number. Decoding begins before the first picture is shown, so
    /// numbers can be lower than all known ones. Those count as evenly spaced.
    fn time(&self, number: i64) -> i64 {
        let index = number - self.first;
        let last = self.times.len() as i64 - 1;
        match usize::try_from(index).ok().and_then(|i| self.times.get(i)) {
            Some(time) => *time,
            None if index < 0 => self.times.front().map_or(number, |first| first + index),
            None => self.times.back().map_or(number, |end| end + index - last),
        }
    }
}

pub struct VideoEncoder {
    ctx: CodecContext,
    time_base: TimeBase,
    fps: FrameRate,
    name: String,
    timeline: Timeline,
}

impl VideoEncoder {
    pub fn open(params: &VideoEncoderParams) -> Result<Self> {
        loader::require()?;
        params.fps.validate()?;
        if params.size.is_empty()
            || !params.size.width.is_multiple_of(2)
            || !params.size.height.is_multiple_of(2)
        {
            return Err(Error::invalid(
                "The output resolution must use even numbers.",
            ));
        }
        if let Some(connection) = quick_sync::take(&params.codec) {
            match Self::open_with(params, Some(connection)) {
                Ok(encoder) => return Ok(encoder),
                // For example because the driver was updated or has crashed in the meantime.
                // FFmpeg then makes a connection itself, which only takes longer.
                Err(e) => tracing::warn!(error = %e.log_line(), "prepared encoder not used"),
            }
        }
        Self::open_with(params, None)
    }

    fn open_with(params: &VideoEncoderParams, connection: Option<Connection>) -> Result<Self> {
        let ff = loader::require()?;
        let codec = find_encoder(ff, &params.codec)?;
        let mut ctx = CodecContext::alloc(ff, codec)?;
        let time_base = TimeBase::new(params.fps.den as i32, params.fps.num as i32);
        let color = params.color.raw();
        {
            let c = ctx.get_mut();
            c.width = params.size.width as c_int;
            c.height = params.size.height as c_int;
            c.pix_fmt = params.pixel_format.raw();
            c.time_base = time_base.raw();
            c.framerate = AVRational {
                num: params.fps.num as c_int,
                den: params.fps.den as c_int,
            };
            c.sample_aspect_ratio = AVRational { num: 1, den: 1 };
            c.colorspace = color.space;
            c.color_primaries = color.primaries;
            c.color_trc = color.trc;
            c.color_range = color.range;
            c.gop_size = params.gop.max(1) as c_int;
            if let Some(b) = params.b_frames {
                c.max_b_frames = b as c_int;
            }
            if let Some(rate) = params.bit_rate {
                c.bit_rate = rate as i64;
            }
            if let Some(rate) = params.max_rate {
                c.rc_max_rate = rate as i64;
            }
            if let Some(size) = params.buffer_size {
                c.rc_buffer_size = size.min(c_int::MAX as u64) as c_int;
            }
            if let Some(q) = params.global_quality {
                c.global_quality = q;
                c.flags |= AV_CODEC_FLAG_QSCALE as c_int;
            }
            if params.global_header {
                c.flags |= AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            }
            if let Some(connection) = connection {
                // Freed together with the context.
                c.hw_device_ctx = connection.into_raw();
            }
        }
        let mut dict = Dict::new(ff, &params.options)?;
        // SAFETY: the context matches `codec`, and `dict` outlives the call.
        let ret = unsafe { ff.codec.avcodec_open2(ctx.as_ptr(), codec, &mut dict.raw) };
        if ret < 0 {
            return Err(open_error(ff, ret, &params.codec));
        }
        let unknown = dict.leftover_keys();
        if !unknown.is_empty() {
            return Err(Error::internal(format!(
                "The encoder \"{}\" does not support these options: {}.",
                params.codec,
                unknown.join(", ")
            )));
        }
        // Encoders may pick a different time base while opening.
        let tb = ctx.get().time_base;
        Ok(Self {
            ctx,
            time_base: TimeBase::new(tb.num, tb.den),
            fps: params.fps,
            name: params.codec.clone(),
            timeline: Timeline::default(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn params(&self) -> Result<CodecParams> {
        CodecParams::from_context(
            self.ctx.ff,
            self.ctx.as_ptr(),
            self.time_base,
            Some(self.fps),
        )
    }

    /// Submits one frame. Its timestamp is a frame index, which may skip numbers.
    pub fn send(&mut self, frame: &VideoFrame) -> Result<()> {
        let mut numbered = frame.share()?;
        numbered.set_pts(self.timeline.push(frame.pts()));
        // SAFETY: the context is open. The encoder takes its own buffer reference.
        let ret = unsafe {
            self.ctx
                .ff
                .codec
                .avcodec_send_frame(self.ctx.as_ptr(), numbered.as_ptr())
        };
        if ret < 0 {
            Err(encode_error(self.ctx.ff, ret))
        } else {
            Ok(())
        }
    }

    /// Signals the end of the stream. Remaining packets follow from `receive`.
    pub fn finish(&mut self) -> Result<()> {
        // SAFETY: a null frame is the documented way to start draining.
        let ret = unsafe {
            self.ctx
                .ff
                .codec
                .avcodec_send_frame(self.ctx.as_ptr(), ptr::null())
        };
        if ret < 0 && ret != AVERROR_EOF {
            Err(encode_error(self.ctx.ff, ret))
        } else {
            Ok(())
        }
    }

    /// The next finished packet, or `None` when the encoder needs more input or
    /// has been drained.
    pub fn receive(&mut self) -> Result<Option<Packet>> {
        let Some(mut packet) = self.ctx.receive(self.time_base)? else {
            return Ok(None);
        };
        packet.compact()?;
        packet.map_times(|number| self.timeline.time(number));
        if packet.duration() == 0 {
            // One frame, expressed in the encoder's time base.
            let ticks = self.fps.frame_duration_ns() as i128 * self.time_base.den as i128
                / (self.time_base.num as i128 * 1_000_000_000);
            packet.set_duration((ticks as i64).max(1));
        }
        Ok(Some(packet))
    }
}

/// Everything needed to open an audio encoder.
#[derive(Debug, Clone)]
pub struct AudioEncoderParams {
    /// FFmpeg encoder name, such as "aac".
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub bit_rate: Option<u64>,
    pub options: Vec<(String, String)>,
    pub global_header: bool,
}

/// Encodes a continuous stream of planar 32-bit float audio.
pub struct AudioEncoder {
    ctx: CodecContext,
    frame: VideoFrame,
    time_base: TimeBase,
    channels: usize,
    frame_samples: usize,
    pending: Vec<Vec<f32>>,
    next_pts: i64,
    drained: bool,
}

impl AudioEncoder {
    pub fn open(params: &AudioEncoderParams) -> Result<Self> {
        let ff = loader::require()?;
        if params.channels == 0 || params.channels > 8 {
            return Err(Error::invalid("Audio must have between 1 and 8 channels."));
        }
        let codec = find_encoder(ff, &params.codec)?;
        let mut ctx = CodecContext::alloc(ff, codec)?;
        let sample_fmt = match params.codec.as_str() {
            "aac" => AVSampleFormat::AV_SAMPLE_FMT_FLTP,
            "libopus" => AVSampleFormat::AV_SAMPLE_FMT_FLT,
            "flac" => AVSampleFormat::AV_SAMPLE_FMT_S32,
            "pcm_f32le" => AVSampleFormat::AV_SAMPLE_FMT_FLT,
            _ => AVSampleFormat::AV_SAMPLE_FMT_S16,
        };
        let time_base = TimeBase::new(1, params.sample_rate as i32);
        {
            let c = ctx.get_mut();
            c.sample_fmt = sample_fmt;
            c.sample_rate = params.sample_rate as c_int;
            c.time_base = time_base.raw();
            if let Some(rate) = params.bit_rate {
                c.bit_rate = rate as i64;
            }
            if params.codec == "flac" {
                c.bits_per_raw_sample = 24;
            }
            if params.global_header {
                c.flags |= AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            }
        }
        // SAFETY: writes a default layout into the context's own field.
        unsafe {
            ff.util
                .av_channel_layout_default(&mut ctx.get_mut().ch_layout, params.channels as c_int);
        }
        let mut dict = Dict::new(ff, &params.options)?;
        // SAFETY: the context matches `codec`, and `dict` outlives the call.
        let ret = unsafe { ff.codec.avcodec_open2(ctx.as_ptr(), codec, &mut dict.raw) };
        if ret < 0 {
            return Err(open_error(ff, ret, &params.codec));
        }
        // PCM encoders accept any block size and report zero.
        let frame_samples = match ctx.get().frame_size {
            n if n > 0 => n as usize,
            _ => 1024,
        };
        let channels = params.channels as usize;
        Ok(Self {
            ctx,
            frame: VideoFrame::empty()?,
            time_base,
            channels,
            frame_samples,
            pending: vec![Vec::with_capacity(frame_samples * 4); channels],
            next_pts: 0,
            drained: false,
        })
    }

    pub fn params(&self) -> Result<CodecParams> {
        CodecParams::from_context(self.ctx.ff, self.ctx.as_ptr(), self.time_base, None)
    }

    /// Queues samples and encodes every complete block. `planes` holds one slice
    /// per channel, all of the same length.
    pub fn push(&mut self, planes: &[&[f32]], out: &mut Vec<Packet>) -> Result<()> {
        if planes.len() != self.channels || planes.iter().any(|p| p.len() != planes[0].len()) {
            return Err(Error::internal(
                "Audio blocks do not match the encoder's channels.",
            ));
        }
        for (queue, plane) in self.pending.iter_mut().zip(planes) {
            queue.extend_from_slice(plane);
        }
        while self.pending[0].len() >= self.frame_samples {
            self.encode_block(self.frame_samples, out)?;
        }
        Ok(())
    }

    /// Encodes the remaining samples and drains the encoder.
    pub fn finish(&mut self, out: &mut Vec<Packet>) -> Result<()> {
        if self.drained {
            return Ok(());
        }
        self.drained = true;
        let left = self.pending[0].len();
        if left > 0 {
            // Pad to a full block. Not every encoder accepts a short last frame.
            for queue in &mut self.pending {
                queue.resize(self.frame_samples, 0.0);
            }
            self.encode_block(self.frame_samples, out)?;
        }
        // SAFETY: a null frame is the documented way to start draining.
        let ret = unsafe {
            self.ctx
                .ff
                .codec
                .avcodec_send_frame(self.ctx.as_ptr(), ptr::null())
        };
        if ret < 0 && ret != AVERROR_EOF {
            return Err(encode_error(self.ctx.ff, ret));
        }
        self.receive_all(out)
    }

    fn encode_block(&mut self, samples: usize, out: &mut Vec<Packet>) -> Result<()> {
        let ff = self.ctx.ff;
        let format = self.ctx.get().sample_fmt;
        let sample_rate = self.ctx.get().sample_rate;
        // SAFETY: releases the previous block, which also resets every field. The
        // layout copy and buffer allocation then use the frame's own memory.
        unsafe {
            ff.util.av_frame_unref(self.frame.as_ptr());
            let f = self.frame.raw_mut();
            f.nb_samples = samples as c_int;
            f.format = format.0;
            f.sample_rate = sample_rate;
            let ret = ff
                .util
                .av_channel_layout_copy(&mut f.ch_layout, &self.ctx.get().ch_layout);
            check(ff, ret, "Could not prepare an audio block.")?;
            let ret = ff.util.av_frame_get_buffer(self.frame.as_ptr(), 0);
            check(ff, ret, "Could not allocate an audio block.")?;
        }
        self.write_samples(format, samples)?;
        self.frame.raw_mut().pts = self.next_pts;
        self.next_pts += samples as i64;
        for queue in &mut self.pending {
            queue.drain(..samples);
        }
        // SAFETY: the context is open and the frame is fully initialised.
        let ret = unsafe {
            ff.codec
                .avcodec_send_frame(self.ctx.as_ptr(), self.frame.as_ptr())
        };
        if ret < 0 {
            return Err(encode_error(ff, ret));
        }
        self.receive_all(out)
    }

    /// Converts queued planar float samples to the encoder's sample format.
    fn write_samples(&mut self, format: AVSampleFormat, samples: usize) -> Result<()> {
        let data = self.frame.raw().data;
        let channels = self.channels;
        /// Interleaves `pending` into `dst` through a conversion function.
        fn interleave<T>(dst: &mut [T], src: &[Vec<f32>], n: usize, f: impl Fn(f32) -> T) {
            let channels = src.len();
            for (ch, plane) in src.iter().enumerate() {
                for (i, v) in plane[..n].iter().enumerate() {
                    dst[i * channels + ch] = f(*v);
                }
            }
        }
        // SAFETY (all branches): `av_frame_get_buffer` allocated `samples` samples per
        // channel in the requested format, aligned for that format. Planar formats
        // use one pointer per channel, and at most eight channels exist.
        match format {
            AVSampleFormat::AV_SAMPLE_FMT_FLTP => {
                for (ch, plane) in self.pending.iter().enumerate() {
                    // SAFETY: see above.
                    let dst =
                        unsafe { std::slice::from_raw_parts_mut(data[ch].cast::<f32>(), samples) };
                    dst.copy_from_slice(&plane[..samples]);
                }
            }
            AVSampleFormat::AV_SAMPLE_FMT_FLT => {
                // SAFETY: see above.
                let dst = unsafe {
                    std::slice::from_raw_parts_mut(data[0].cast::<f32>(), samples * channels)
                };
                interleave(dst, &self.pending, samples, |v| v);
            }
            AVSampleFormat::AV_SAMPLE_FMT_S16 => {
                // SAFETY: see above.
                let dst = unsafe {
                    std::slice::from_raw_parts_mut(data[0].cast::<i16>(), samples * channels)
                };
                interleave(dst, &self.pending, samples, |v| {
                    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
                });
            }
            AVSampleFormat::AV_SAMPLE_FMT_S32 => {
                // SAFETY: see above.
                let dst = unsafe {
                    std::slice::from_raw_parts_mut(data[0].cast::<i32>(), samples * channels)
                };
                // 24 significant bits in the upper part of each sample.
                interleave(dst, &self.pending, samples, |v| {
                    ((v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32) << 8
                });
            }
            _ => return Err(Error::internal("Unexpected audio sample format.")),
        }
        Ok(())
    }

    fn receive_all(&mut self, out: &mut Vec<Packet>) -> Result<()> {
        while let Some(packet) = self.ctx.receive(self.time_base)? {
            out.push(packet);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SearchPaths, load};

    /// Decoding and display times of an encoder with two B-frames between other pictures,
    /// for pictures with the given times.
    fn reordered(times: &[i64]) -> Vec<(i64, i64)> {
        let mut timeline = Timeline::default();
        let numbers: Vec<i64> = times.iter().map(|t| timeline.push(*t)).collect();
        let mut order = vec![0];
        for group in numbers[1..].chunks(3) {
            order.extend(group.last());
            order.extend(&group[..group.len() - 1]);
        }
        let delay = 2;
        (0..)
            .zip(order)
            .map(|(n, shown)| (timeline.time(n - delay), timeline.time(shown)))
            .collect()
    }

    #[test]
    fn decoding_times_stay_in_order_when_pictures_are_missing() {
        let complete: Vec<i64> = (0..31).collect();
        assert_eq!(
            reordered(&complete)[..5],
            [(-2, 0), (-1, 3), (0, 1), (1, 2), (2, 6)]
        );
        for gap in 1..40 {
            for at in 1..30 {
                let times: Vec<i64> = (0..31)
                    .map(|t| if t < at { 100 + t } else { 100 + t + gap })
                    .collect();
                let packets = reordered(&times);
                let mut shown: Vec<i64> = packets.iter().map(|p| p.1).collect();
                shown.sort_unstable();
                assert_eq!(shown, times);
                assert!(packets.windows(2).all(|w| w[0].0 < w[1].0), "{packets:?}");
                assert!(
                    packets.iter().all(|(decoded, shown)| decoded <= shown),
                    "{packets:?}"
                );
            }
        }
    }

    #[test]
    fn only_the_latest_times_are_kept() {
        let mut timeline = Timeline::default();
        for t in 0..5000 {
            assert_eq!(timeline.push(t * 3), t);
        }
        assert_eq!(timeline.times.len(), Timeline::LIMIT);
        assert_eq!((timeline.time(4999), timeline.time(4000)), (14_997, 12_000));
        // Unknown ones continue in both directions without a jump.
        assert_eq!(timeline.time(5001), 14_999);
        assert_eq!(timeline.time(3975), 3976 * 3 - 1);
    }

    /// Some encoders take a buffer for the largest packet that is possible. Hundreds of
    /// packets may wait for a disk or the network, and with Quick Sync that were gigabytes.
    #[test]
    fn packets_hold_no_more_memory_than_they_need() {
        load(&SearchPaths::default()).unwrap();
        let size = Size::new(640, 360);
        let mut encoder = VideoEncoder::open(&VideoEncoderParams {
            codec: "libsvtav1".into(),
            size,
            fps: FrameRate::whole(30),
            pixel_format: PixelFormat::Yuv420p,
            color: ColorInfo::default(),
            bit_rate: None,
            max_rate: None,
            buffer_size: None,
            gop: 300,
            b_frames: None,
            global_quality: None,
            options: [
                ("preset", "11"),
                ("crf", "20"),
                ("svtav1-params", "rtc=1:pred-struct=1"),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .to_vec(),
            global_header: true,
        })
        .unwrap();
        // The noise takes a large packet, and repeating it hardly anything.
        let mut picture = VideoFrame::new(PixelFormat::Yuv420p, size).unwrap();
        let mut seed = 1u32;
        for value in picture.plane_mut(0).unwrap() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *value = (seed >> 24) as u8;
        }
        (1..3).for_each(|n| picture.plane_mut(n).unwrap().fill(128));
        picture.set_color(ColorInfo::default());
        let mut packets = Vec::new();
        for n in 0..40 {
            picture.set_pts(n);
            encoder.send(&picture).unwrap();
            packets.extend(std::iter::from_fn(|| encoder.receive().unwrap()));
        }
        encoder.finish().unwrap();
        packets.extend(std::iter::from_fn(|| encoder.receive().unwrap()));

        let sizes = packets.iter().map(Packet::size);
        assert!(sizes.clone().max() > Some(40_000), "one large packet");
        assert!(sizes.min() < Some(2_000), "and small ones");
        for packet in &packets {
            // SAFETY: the packet comes from an encoder, so it is valid and has a buffer.
            let allocated = unsafe { (*(*packet.as_ptr()).buf).size };
            assert!(
                allocated < packet.size() + 5000,
                "{allocated} bytes for {}",
                packet.size()
            );
        }
    }
}
