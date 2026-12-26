//! Decoding of media files into frames and audio blocks.

use std::collections::VecDeque;
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use recadra_core::{Error, ErrorKind, Result};

use crate::TimeBase;
use crate::encoder::CodecContext;
use crate::error::{AVERROR_EAGAIN, AVERROR_EOF, check, make};
use crate::ffi::types::*;
use crate::frame::{PixelFormat, VideoFrame};
use crate::input::{Input, MediaInfo, StreamKind};
use crate::muxer::Interrupt;
use crate::packet::{NO_PTS, Packet};
use crate::resample::AudioConverter;
use crate::scale::Scaler;

/// What the decoder should produce.
#[derive(Debug, Clone, Copy)]
pub struct MediaDecoderOptions {
    pub audio_rate: u32,
    pub audio_channels: u32,
}

/// The sound that a decoder produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundChoice {
    /// The track that players choose, too.
    Best,
    /// A track by its number, starting with zero.
    Track(usize),
    None,
}

/// One decoded piece of media. Times are relative to the start of the file.
pub enum Decoded {
    /// A picture in NV12 or BGRA.
    Video { frame: VideoFrame, pts_ns: i64 },
    /// Planar audio, one vector per channel.
    Audio { planes: Vec<Vec<f32>>, pts_ns: i64 },
    /// End of the file.
    End,
}

struct StreamDecoder {
    index: usize,
    ctx: CodecContext,
    time_base: TimeBase,
    next_pts_ns: i64,
}

impl StreamDecoder {
    fn open(input: &Input, index: usize, threads: u32) -> Result<Self> {
        let ff = input.ff;
        let params = input.params(index);
        // SAFETY: looks up a static descriptor.
        let codec = unsafe { ff.codec.avcodec_find_decoder(params.codec_id) };
        if codec.is_null() {
            return Err(Error::unsupported(
                "This file uses a codec that cannot be decoded.",
            ));
        }
        let mut ctx = CodecContext::alloc(ff, codec)?;
        // SAFETY: context and parameters are valid.
        let ret = unsafe { ff.codec.avcodec_parameters_to_context(ctx.as_ptr(), params) };
        check(ff, ret, "The file's codec settings could not be read.")?;
        let time_base = input.time_base(index);
        ctx.get_mut().pkt_timebase = time_base.raw();
        ctx.get_mut().thread_count = threads as i32;
        // SAFETY: the context matches `codec`.
        let ret = unsafe { ff.codec.avcodec_open2(ctx.as_ptr(), codec, ptr::null_mut()) };
        check(ff, ret, "The file's codec could not be started.")?;
        Ok(Self {
            index,
            ctx,
            time_base,
            next_pts_ns: 0,
        })
    }

    /// Submits a packet, or the end of the stream. Damaged packets are skipped.
    fn send(&mut self, packet: Option<&Packet>) -> Result<()> {
        let ff = self.ctx.ff;
        let raw = packet.map_or(ptr::null(), |p| p.as_ptr().cast_const());
        // SAFETY: the context is open. A null packet starts draining.
        let ret = unsafe { ff.codec.avcodec_send_packet(self.ctx.as_ptr(), raw) };
        if ret < 0 && ret != AVERROR_EOF && ret != AVERROR_EAGAIN {
            let err = make(ff, ret, "Part of the file could not be decoded.");
            if err.kind != ErrorKind::Decoder {
                return Err(err);
            }
            tracing::debug!(error = %err.log_line(), "skipped damaged packet");
        }
        Ok(())
    }

    fn receive(&mut self, start_ns: i64) -> Result<Option<(VideoFrame, i64)>> {
        let ff = self.ctx.ff;
        let frame = VideoFrame::empty()?;
        // SAFETY: the context is open and the frame is blank.
        let ret = unsafe {
            ff.codec
                .avcodec_receive_frame(self.ctx.as_ptr(), frame.as_ptr())
        };
        match ret {
            AVERROR_EAGAIN | AVERROR_EOF => return Ok(None),
            ret if ret < 0 => {
                let err = make(ff, ret, "Part of the file could not be decoded.");
                if err.kind == ErrorKind::Decoder {
                    return Ok(None);
                }
                return Err(err);
            }
            _ => {}
        }
        let raw = frame.raw();
        let pts_ns = if raw.best_effort_timestamp != NO_PTS {
            self.time_base.to_ns(raw.best_effort_timestamp) - start_ns
        } else {
            self.next_pts_ns
        };
        let duration = if raw.nb_samples > 0 && raw.sample_rate > 0 {
            raw.nb_samples as i64 * 1_000_000_000 / raw.sample_rate as i64
        } else {
            self.time_base.to_ns(raw.duration)
        };
        self.next_pts_ns = pts_ns + duration;
        Ok(Some((frame, pts_ns)))
    }

    fn flush(&mut self) {
        // SAFETY: the context is open. Resets internal buffers after a seek.
        unsafe { self.ctx.ff.codec.avcodec_flush_buffers(self.ctx.as_ptr()) };
    }
}

/// Decodes the best video stream and one audio stream of a local file.
pub struct MediaDecoder {
    input: Input,
    video: Option<StreamDecoder>,
    audio: Option<StreamDecoder>,
    scaler: Option<Scaler>,
    converter: Option<(AudioConverter, i32, i32, i32)>,
    options: MediaDecoderOptions,
    queue: VecDeque<Decoded>,
    draining: bool,
    info: MediaInfo,
}

impl MediaDecoder {
    pub fn open(
        path: &Path,
        options: MediaDecoderOptions,
        interrupt: Arc<Interrupt>,
    ) -> Result<Self> {
        Self::open_with(path, options, SoundChoice::Best, 0, interrupt)
    }

    /// Zero lets FFmpeg choose the number of threads. Every thread keeps pictures in memory
    /// and only helps when several of them are decoded.
    pub fn open_with(
        path: &Path,
        options: MediaDecoderOptions,
        sound: SoundChoice,
        threads: u32,
        interrupt: Arc<Interrupt>,
    ) -> Result<Self> {
        let input = Input::open(path, interrupt)?;
        let info = input.info();
        let sound = match sound {
            SoundChoice::Best => input.best_stream(AVMediaType::AVMEDIA_TYPE_AUDIO),
            SoundChoice::Track(number) => {
                let tracks = info.streams.iter().enumerate();
                let track = tracks
                    .filter(|(_, s)| s.kind == StreamKind::Audio)
                    .nth(number)
                    .ok_or_else(|| {
                        Error::not_found(format!("The file has no track {}.", number + 1))
                    })?;
                Some(track.0)
            }
            SoundChoice::None => None,
        };
        let open = |stream: Option<usize>| {
            stream
                .map(|index| StreamDecoder::open(&input, index, threads))
                .transpose()
        };
        let video = open(input.best_stream(AVMediaType::AVMEDIA_TYPE_VIDEO))?;
        let audio = open(sound)?;
        if video.is_none() && audio.is_none() {
            return Err(Error::unsupported("The file contains no audio or video."));
        }
        Ok(Self {
            input,
            video,
            audio,
            scaler: None,
            converter: None,
            options,
            queue: VecDeque::new(),
            draining: false,
            info,
        })
    }

    pub fn info(&self) -> &MediaInfo {
        &self.info
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Continues decoding from the keyframe at or before `position_ns`.
    pub fn seek(&mut self, position_ns: i64) -> Result<()> {
        if position_ns == 0 {
            let index = |d: &Option<StreamDecoder>| d.as_ref().map(|d| d.index);
            self.input.rewind(index(&self.video), index(&self.audio))?;
        } else {
            self.input.seek(position_ns)?;
        }
        self.queue.clear();
        self.draining = false;
        // The converter keeps samples from the old position.
        self.converter = None;
        for decoder in [&mut self.video, &mut self.audio].into_iter().flatten() {
            decoder.flush();
            decoder.next_pts_ns = position_ns;
        }
        Ok(())
    }

    /// The next frame or audio block, in the order they are stored in the file.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Decoded> {
        loop {
            if let Some(item) = self.queue.pop_front() {
                return Ok(item);
            }
            if self.draining {
                return Ok(Decoded::End);
            }
            match self.input.read()? {
                Some(packet) => {
                    let index = packet.stream_index() as usize;
                    if self.video.as_ref().is_some_and(|d| d.index == index) {
                        self.decode_video(Some(&packet))?;
                    } else if self.audio.as_ref().is_some_and(|d| d.index == index) {
                        self.decode_audio(Some(&packet))?;
                    }
                }
                None => {
                    self.draining = true;
                    self.decode_video(None)?;
                    self.decode_audio(None)?;
                }
            }
        }
    }

    fn decode_video(&mut self, packet: Option<&Packet>) -> Result<()> {
        let start = self.input.start_ns();
        let Some(decoder) = &mut self.video else {
            return Ok(());
        };
        decoder.send(packet)?;
        while let Some((frame, pts_ns)) = decoder.receive(start)? {
            let frame = convert_picture(&mut self.scaler, frame)?;
            self.queue.push_back(Decoded::Video { frame, pts_ns });
        }
        Ok(())
    }

    fn decode_audio(&mut self, packet: Option<&Packet>) -> Result<()> {
        let start = self.input.start_ns();
        let Some(decoder) = &mut self.audio else {
            return Ok(());
        };
        decoder.send(packet)?;
        while let Some((frame, pts_ns)) = decoder.receive(start)? {
            let raw = frame.raw();
            // What a format stores before position zero only prepares the decoder. FFmpeg
            // removes it after opening a file, but not always after rewinding it.
            // Matroska rounds times to milliseconds.
            if pts_ns < 0 && decoder.next_pts_ns < 1_000_000 {
                continue;
            }
            let key = (raw.format, raw.sample_rate, raw.ch_layout.nb_channels);
            let reuse = matches!(&self.converter, Some((_, f, r, c)) if (*f, *r, *c) == key);
            if !reuse {
                let converter =
                    AudioConverter::new(raw, self.options.audio_rate, self.options.audio_channels)?;
                self.converter = Some((converter, key.0, key.1, key.2));
            }
            let Some((converter, ..)) = &mut self.converter else {
                continue;
            };
            let planes = converter.convert(raw)?;
            if planes.first().is_some_and(|p| !p.is_empty()) {
                self.queue.push_back(Decoded::Audio { planes, pts_ns });
            }
        }
        Ok(())
    }
}

/// Brings a decoded picture into NV12, or BGRA when it is RGB or has alpha.
fn convert_picture(scaler: &mut Option<Scaler>, frame: VideoFrame) -> Result<VideoFrame> {
    if matches!(frame.format(), Some(PixelFormat::Nv12 | PixelFormat::Bgra)) {
        return Ok(frame);
    }
    if !scaler.as_ref().is_some_and(|s| s.matches(&frame)) {
        let ff = crate::loader::require()?;
        // SAFETY: looks up a static descriptor. Null means an unknown format.
        let desc = unsafe {
            ff.util
                .av_pix_fmt_desc_get(AVPixelFormat(frame.raw().format))
        };
        if desc.is_null() {
            return Err(Error::unsupported(
                "This video uses an unknown pixel format.",
            ));
        }
        // SAFETY: non-null descriptors are static.
        let flags = unsafe { (*desc).flags };
        let keep_rgb = flags & (AV_PIX_FMT_FLAG_ALPHA | AV_PIX_FMT_FLAG_RGB) as u64 != 0;
        let target = if keep_rgb {
            PixelFormat::Bgra
        } else {
            PixelFormat::Nv12
        };
        *scaler = Some(Scaler::new(&frame, target)?);
    }
    match scaler {
        Some(s) => s.convert(&frame),
        None => Err(Error::internal("No converter for this video format.")),
    }
}
