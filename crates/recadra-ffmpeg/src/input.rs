//! Reading media files.

use core::ffi::{CStr, c_int};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use recadra_core::Result;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::TimeBase;
use crate::encoder::{Dict, cstring};
use crate::error::{AVERROR_EOF, check, make, out_of_memory};
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};
use crate::muxer::{Interrupt, c_text, file_url};
use crate::packet::{NO_PTS, Packet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StreamKind {
    Video,
    Audio,
    Other,
}

/// Facts about one stream in a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StreamInfo {
    pub kind: StreamKind,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub sample_rate: u32,
    pub channels: u32,
    pub title: String,
}

/// Facts about a media file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MediaInfo {
    pub container: String,
    /// Zero when the file does not state a duration, which is typical for a
    /// recording that was interrupted.
    pub duration_ms: u64,
    pub bit_rate: u64,
    pub streams: Vec<StreamInfo>,
}

impl MediaInfo {
    pub fn video(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == StreamKind::Video)
    }

    pub fn audio_streams(&self) -> impl Iterator<Item = &StreamInfo> {
        self.streams.iter().filter(|s| s.kind == StreamKind::Audio)
    }
}

/// An opened input file.
pub(crate) struct Input {
    pub ctx: NonNull<AVFormatContext>,
    pub ff: &'static Ffmpeg,
    // Kept alive for the interrupt callback stored in `ctx`.
    _interrupt: Arc<Interrupt>,
}

// SAFETY: exclusively owned, no thread affinity.
unsafe impl Send for Input {}

impl Input {
    pub fn open(path: &Path, interrupt: Arc<Interrupt>) -> Result<Self> {
        let ff = loader::require()?;
        // Fail with a clear message before FFmpeg produces a generic one.
        std::fs::metadata(path)?;
        let url = cstring(&file_url(path)?)?;
        // SAFETY: allocates a context that is either consumed by open_input, which
        // frees it on failure, or owned by the returned value.
        let raw = unsafe { ff.format.avformat_alloc_context() };
        let mut raw = NonNull::new(raw)
            .ok_or_else(|| out_of_memory("a media file"))?
            .as_ptr();
        // A playlist or crafted file must not make the app open network
        // connections, so only local files are allowed.
        let options = [("protocol_whitelist".to_owned(), "file".to_owned())];
        let mut dict = Dict::new(ff, &options)?;
        // SAFETY: `raw` is a fresh context and the callback state outlives it.
        let ret = unsafe {
            (*raw).interrupt_callback = interrupt.callback();
            ff.format
                .avformat_open_input(&mut raw, url.as_ptr(), ptr::null(), &mut dict.raw)
        };
        check(
            ff,
            ret,
            "The file could not be opened. It may be damaged or not a media file.",
        )?;
        let ctx = NonNull::new(raw).ok_or_else(|| out_of_memory("a media file"))?;
        let input = Self {
            ctx,
            ff,
            _interrupt: interrupt,
        };
        // SAFETY: the context is open.
        let ret = unsafe {
            ff.format
                .avformat_find_stream_info(ctx.as_ptr(), ptr::null_mut())
        };
        check(ff, ret, "The file contains no readable audio or video.")?;
        Ok(input)
    }

    pub fn raw(&self) -> &AVFormatContext {
        // SAFETY: valid for the lifetime of `self`.
        unsafe { self.ctx.as_ref() }
    }

    pub fn streams(&self) -> &[*mut AVStream] {
        let raw = self.raw();
        if raw.nb_streams == 0 {
            return &[];
        }
        // SAFETY: FFmpeg keeps `nb_streams` valid pointers at `streams`.
        unsafe { std::slice::from_raw_parts(raw.streams, raw.nb_streams as usize) }
    }

    pub fn stream(&self, index: usize) -> &AVStream {
        // SAFETY: every entry in the list is a valid stream owned by the context.
        unsafe { &*self.streams()[index] }
    }

    pub fn params(&self, index: usize) -> &AVCodecParameters {
        // SAFETY: `codecpar` is always allocated for a stream.
        unsafe { &*self.stream(index).codecpar }
    }

    pub fn time_base(&self, index: usize) -> TimeBase {
        let tb = self.stream(index).time_base;
        TimeBase::new(tb.num, tb.den)
    }

    pub fn duration_ns(&self) -> Option<i64> {
        let d = self.raw().duration;
        (d != NO_PTS && d > 0).then(|| d * 1000)
    }

    pub fn start_ns(&self) -> i64 {
        let s = self.raw().start_time;
        if s == NO_PTS { 0 } else { s * 1000 }
    }

    /// Picks the stream FFmpeg considers best, for example the default track.
    pub fn best_stream(&self, kind: AVMediaType) -> Option<usize> {
        // SAFETY: the context is open. No decoder is requested.
        let ret = unsafe {
            self.ff
                .format
                .av_find_best_stream(self.ctx.as_ptr(), kind, -1, -1, ptr::null_mut(), 0)
        };
        usize::try_from(ret).ok()
    }

    /// Reads the next packet, or `None` at the end of the file.
    pub fn read(&mut self) -> Result<Option<Packet>> {
        let mut packet = Packet::empty(TimeBase::NANOS)?;
        // SAFETY: the context is open and the packet is blank.
        let ret = unsafe {
            self.ff
                .format
                .av_read_frame(self.ctx.as_ptr(), packet.as_ptr())
        };
        if ret == AVERROR_EOF {
            return Ok(None);
        }
        if ret < 0 {
            return Err(make(self.ff, ret, "The file could not be read."));
        }
        let index = packet.stream_index() as usize;
        packet.set_time_base(self.time_base(index));
        Ok(Some(packet))
    }

    /// Seeks to the keyframe at or before `position_ns` from the start.
    pub fn seek(&mut self, position_ns: i64) -> Result<()> {
        let ts = (position_ns + self.start_ns()) / 1000;
        // SAFETY: the context is open. Stream -1 uses AV_TIME_BASE units.
        let ret = unsafe {
            self.ff
                .format
                .avformat_seek_file(self.ctx.as_ptr(), -1, i64::MIN, ts, ts, 0)
        };
        check(self.ff, ret, "This file does not support seeking.").map(|_| ())
    }

    /// Goes back to the very beginning. The arguments are the streams that are used.
    ///
    /// MP4, MOV and Matroska files keep some compressed sound from before position zero.
    /// Without it, the first milliseconds are too quiet. A normal seek follows the
    /// pictures and leaves it out, so these files are rewound along the sound.
    pub fn rewind(&mut self, pictures: Option<usize>, sound: Option<usize>) -> Result<()> {
        if let Some(sound) = sound.filter(|s| self.can_rewind_along(*s, pictures)) {
            let stream = self.stream(sound);
            let (index, ts) = (
                stream.index,
                stream.start_time - self.ticks_per_second(sound),
            );
            // SAFETY: the context is open and the stream belongs to it.
            let ret = unsafe {
                self.ff
                    .format
                    .avformat_seek_file(self.ctx.as_ptr(), index, i64::MIN, ts, ts, 0)
            };
            if ret >= 0 {
                return Ok(());
            }
        }
        self.seek(0)
    }

    fn ticks_per_second(&self, index: usize) -> i64 {
        let tb = self.stream(index).time_base;
        i64::from(tb.den) / i64::from(tb.num.max(1))
    }

    /// Pictures that start before the sound would be skipped. Other formats are read
    /// from one position in the file, where pictures can be stored before the sound.
    fn can_rewind_along(&self, sound: usize, pictures: Option<usize>) -> bool {
        // SAFETY: the format of an open input and its name are static.
        let name = unsafe { CStr::from_ptr((*self.raw().iformat).name) }.to_bytes();
        let start = |index: usize| {
            let start = self.stream(index).start_time;
            (start != NO_PTS).then(|| self.time_base(index).to_ns(start))
        };
        let Some(sound) = start(sound) else {
            return false;
        };
        (name.starts_with(b"mov") || name.starts_with(b"matroska"))
            && pictures.is_none_or(|p| start(p).is_some_and(|p| sound <= p))
    }

    pub fn info(&self) -> MediaInfo {
        let raw = self.raw();
        let streams = (0..self.streams().len())
            .map(|i| {
                let (p, s) = (self.params(i), self.stream(i));
                let kind = match p.codec_type {
                    AVMediaType::AVMEDIA_TYPE_VIDEO => StreamKind::Video,
                    AVMediaType::AVMEDIA_TYPE_AUDIO => StreamKind::Audio,
                    _ => StreamKind::Other,
                };
                let rate = s.avg_frame_rate;
                let is_video = kind == StreamKind::Video;
                StreamInfo {
                    kind,
                    // SAFETY: returns a static string for every codec id.
                    codec: c_text(unsafe { self.ff.codec.avcodec_get_name(p.codec_id) }),
                    width: p.width.max(0) as u32,
                    height: p.height.max(0) as u32,
                    fps: if is_video && rate.den > 0 {
                        rate.num as f64 / rate.den as f64
                    } else {
                        0.0
                    },
                    sample_rate: p.sample_rate.max(0) as u32,
                    channels: p.ch_layout.nb_channels.max(0) as u32,
                    title: self
                        .tag(s.metadata, "title")
                        .or_else(|| self.tag(s.metadata, "handler_name"))
                        .unwrap_or_default(),
                }
            })
            .collect();
        MediaInfo {
            // SAFETY: `iformat` is set for every opened input.
            container: c_text(unsafe { (*raw.iformat).name }),
            duration_ms: self.duration_ns().unwrap_or(0) as u64 / 1_000_000,
            bit_rate: raw.bit_rate.max(0) as u64,
            streams,
        }
    }

    fn tag(&self, dict: *const AVDictionary, key: &str) -> Option<String> {
        let mut entry: *const AVDictionaryEntry = ptr::null();
        loop {
            // SAFETY: iterates a dictionary owned by the open context.
            entry = unsafe { self.ff.util.av_dict_iterate(dict, entry) };
            if entry.is_null() {
                return None;
            }
            // SAFETY: a non-null entry has valid strings.
            let (k, v) = unsafe { (c_text((*entry).key), c_text((*entry).value)) };
            if k.eq_ignore_ascii_case(key) {
                return Some(v);
            }
        }
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let mut raw = self.ctx.as_ptr();
        // SAFETY: closes and frees the context exactly once.
        unsafe { self.ff.format.avformat_close_input(&mut raw) };
    }
}

/// Reads the properties of a media file.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    Ok(Input::open(path, Interrupt::new())?.info())
}

/// Reads the encoded packets of a file in the order in which they are stored.
pub struct PacketReader(Input);

impl PacketReader {
    pub fn open(path: &Path) -> Result<Self> {
        Input::open(path, Interrupt::new()).map(Self)
    }

    /// The next packet, or `None` at the end of the file.
    pub fn next_packet(&mut self) -> Result<Option<Packet>> {
        self.0.read()
    }
}

pub(crate) const fn as_c_int(value: u32) -> c_int {
    value as c_int
}
