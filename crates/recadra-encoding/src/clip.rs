//! Clips: a part of a recording as a file of its own, also in the shape of a phone.
//!
//! The recording is decoded and encoded again, so that a clip begins and ends exactly where
//! the user wants it. Only [`ClipPicture::Copy`] takes over what is in the file.

use std::path::Path;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, bounded};
use recadra_core::thread::work_in_background;
use recadra_core::{Error, ErrorKind, FrameRate, Result, Size};
use recadra_ffmpeg::{
    Area, AudioEncoder, AudioEncoderParams, Decoded, Interrupt, MediaDecoder, MediaDecoderOptions,
    MediaInfo, Muxer, MuxerStream, Packet, PixelFormat, Scaler, SoundChoice, VideoEncoder,
    VideoFrame, probe,
};
use recadra_project::profile::{RateControl, VideoCodec, VideoEncoderSettings};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::detect::{EncoderReport, candidates};
use crate::session::open_video;
use crate::settings::{OutputFormat, Purpose};

/// The size that phones show without borders. TikTok and YouTube Shorts expect it.
const TALL: Size = Size::new(1080, 1920);

/// These services do not show more pictures per second.
const TALL_MAX_FPS: f64 = 60.0;

/// The background of a whole picture is this small when it is blurred.
const SMALL: Size = Size::new(72, 128);

/// Decoding begins this much earlier. Compressed sound depends on the piece before it, and
/// files store sound a little before or after the pictures of the same time.
const LEAD_NS: i64 = 500_000_000;

const SOUND: MediaDecoderOptions = MediaDecoderOptions {
    audio_rate: 48_000,
    audio_channels: 2,
};
const SOUND_KBPS: u64 = 192;

/// Times of sound in files are rounded. Only larger differences are gaps.
const GAP: i64 = SOUND.audio_rate as i64 * 30 / 1000;

/// What a clip shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ClipPicture {
    /// Copies the part without encoding it again. That is quick and keeps the quality and
    /// all tracks, but the clip begins at the keyframe at or before the start.
    Copy,
    /// The picture as it was recorded.
    Original,
    /// A part of the picture that fills a phone, from 0 at the left edge to 1 at the right.
    VerticalPart { position: f32 },
    /// The whole picture in the middle of a phone, in front of a blurred one.
    VerticalWhole,
}

impl ClipPicture {
    fn is_vertical(self) -> bool {
        matches!(self, Self::VerticalPart { .. } | Self::VerticalWhole)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClipSettings {
    pub start_ms: u64,
    pub end_ms: u64,
    pub picture: ClipPicture,
    /// Number of the track, starting with zero, or nothing for a clip without sound.
    pub track: Option<u8>,
}

impl ClipSettings {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.end_ms <= self.start_ms {
            return Err(Error::invalid(
                "The end of a clip has to be after the start.",
            ));
        }
        match self.picture {
            ClipPicture::VerticalPart { position } if !(0.0..=1.0).contains(&position) => {
                Err(Error::invalid("This part is not inside the picture."))
            }
            _ => Ok(()),
        }
    }

    /// What is added to the name of the recording.
    pub(crate) fn suffix(&self) -> &'static str {
        if self.picture.is_vertical() {
            " (vertical)"
        } else {
            " (clip)"
        }
    }

    pub(crate) fn range_ns(&self) -> std::ops::Range<i64> {
        let ns = |ms: u64| (ms as i64).saturating_mul(1_000_000);
        ns(self.start_ms)..ns(self.end_ms)
    }
}

/// What the user needs to know about a recording to cut a clip out of it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ClipSource {
    pub duration_ms: u64,
    pub size: Size,
    pub fps: f64,
    /// Names of the tracks. They can be empty.
    pub tracks: Vec<String>,
}

impl ClipSource {
    fn new(info: &MediaInfo) -> Result<Self> {
        let video = info
            .video()
            .ok_or_else(|| Error::unsupported("The recording has no picture."))?;
        if info.duration_ms == 0 {
            return Err(Error::unsupported(
                "The recording is not complete. Repair it first.",
            ));
        }
        Ok(Self {
            duration_ms: info.duration_ms,
            size: Size::new(video.width, video.height),
            fps: video.fps,
            tracks: info.audio_streams().map(|s| s.title.clone()).collect(),
        })
    }

    /// The exact frame rate. Files only state it approximately.
    fn rate(&self) -> FrameRate {
        let whole = self.fps.round() as u32;
        if whole == 0 || whole > FrameRate::MAX_FPS {
            return FrameRate::whole(30);
        }
        let broadcast = FrameRate::new(whole * 1000, 1001);
        if (self.fps - broadcast.as_f64()).abs() < (self.fps - whole as f64).abs() {
            broadcast
        } else {
            FrameRate::whole(whole)
        }
    }
}

/// Reads what the user needs to know before cutting a clip.
pub fn clip_source(path: &Path) -> Result<ClipSource> {
    ClipSource::new(&probe(path)?)
}

/// A picture of a recording in BGRA, without gaps between its rows.
pub struct StillPicture {
    pub size: Size,
    pub pixels: Vec<u8>,
}

/// The picture at a time of a recording, scaled to `height`. Without `exact` it is the
/// keyframe at or before that time, which is much quicker.
pub fn still_picture(path: &Path, at_ms: u64, height: u32, exact: bool) -> Result<StillPicture> {
    // A keyframe is a single picture.
    let threads = u32::from(!exact);
    let sound = SoundChoice::None;
    let mut decoder = MediaDecoder::open_with(path, SOUND, sound, threads, Interrupt::new())?;
    let rate = ClipSource::new(decoder.info())?.rate();
    let at = (at_ms as i64).saturating_mul(1_000_000);
    decoder.seek(at)?;
    let mut last = None;
    let frame = loop {
        match decoder.next()? {
            Decoded::Video { frame, pts_ns } => {
                if !exact || pts_ns >= at - rate.frame_duration_ns() / 2 {
                    break Some(frame);
                }
                last = Some(frame);
            }
            Decoded::Audio { .. } => {}
            Decoded::End => break last,
        }
    };
    let frame = frame.ok_or_else(no_picture)?;
    let whole = frame.size();
    let height = height.clamp(16, whole.height.max(16));
    let width = even(height as f64 * whole.width as f64 / whole.height as f64);
    let size = Size::new(width, even(height as f64));
    let small =
        Scaler::resizing(&frame, Area::whole(whole), PixelFormat::Bgra, size)?.convert(&frame)?;
    let row = size.width as usize * 4;
    let rows = small
        .plane(0)
        .ok_or_else(no_picture)?
        .chunks(small.stride(0));
    Ok(StillPicture {
        size,
        pixels: rows
            .take(size.height as usize)
            .flat_map(|r| &r[..row])
            .copied()
            .collect(),
    })
}

fn no_picture() -> Error {
    Error::invalid("The recording has no picture in this part.")
}

/// The nearest even number. Two pixels share their color, so sizes are even.
fn even(length: f64) -> u32 {
    ((length / 2.0).round() as u32 * 2).max(2)
}

/// The largest part of a picture with the shape of `shape`. `position` moves it along the
/// side on which there is room.
fn part(picture: Size, shape: Size, position: f32) -> Area {
    let (width, height) = (picture.width as f64, picture.height as f64);
    let aspect = shape.width as f64 / shape.height as f64;
    let (w, h) = if width / height > aspect {
        (height * aspect, height)
    } else {
        (width, width / aspect)
    };
    let size = Size::new(even(w).min(picture.width), even(h).min(picture.height));
    let along = |all: u32, part: u32| even_down((all - part) as f64 * f64::from(position));
    Area {
        x: along(picture.width, size.width),
        y: along(picture.height, size.height),
        size,
    }
}

fn even_down(length: f64) -> u32 {
    length as u32 & !1
}

/// The largest size with the shape of `picture` that fits into `room`.
fn fitting(picture: Size, room: Size) -> Size {
    let scale =
        (room.width as f64 / picture.width as f64).min(room.height as f64 / picture.height as f64);
    Size::new(
        even(picture.width as f64 * scale).min(room.width),
        even(picture.height as f64 * scale).min(room.height),
    )
}

/// Makes the pictures of a clip out of those of a recording.
enum Composer {
    Keep,
    Scale(Scaler),
    Layers {
        small: Scaler,
        background: Scaler,
        picture: Scaler,
        at: (usize, usize),
    },
}

impl Composer {
    /// `first` is a picture of the recording. All others are like it.
    fn new(picture: ClipPicture, first: &VideoFrame, format: PixelFormat) -> Result<Self> {
        let whole = first.size();
        let resize = |from, size| Scaler::resizing(first, from, format, size);
        Ok(match picture {
            ClipPicture::Copy | ClipPicture::Original => {
                let size = Size::new(whole.width & !1, whole.height & !1);
                if first.format() == Some(format) && size == whole {
                    Self::Keep
                } else {
                    Self::Scale(resize(Area { x: 0, y: 0, size }, size)?)
                }
            }
            ClipPicture::VerticalPart { position } => {
                Self::Scale(resize(part(whole, TALL, position), TALL)?)
            }
            ClipPicture::VerticalWhole => {
                let behind = part(whole, TALL, 0.5);
                let mut small = Scaler::resizing(first, behind, PixelFormat::Nv12, SMALL)?;
                let sample = small.convert(first)?;
                let size = fitting(whole, TALL);
                let middle = |all: u32, part: u32| even_down((all - part) as f64 / 2.0) as usize;
                Self::Layers {
                    background: Scaler::resizing(&sample, Area::whole(SMALL), format, TALL)?,
                    small,
                    picture: resize(Area::whole(whole), size)?,
                    at: (
                        middle(TALL.width, size.width),
                        middle(TALL.height, size.height),
                    ),
                }
            }
        })
    }

    fn compose(&mut self, source: &VideoFrame) -> Result<VideoFrame> {
        match self {
            Self::Keep => source.share(),
            Self::Scale(scaler) => scaler.convert(source),
            Self::Layers {
                small,
                background,
                picture,
                at,
            } => {
                let mut behind = small.convert(source)?;
                soften(&mut behind)?;
                let mut canvas = background.convert(&behind)?;
                paste(&picture.convert(source)?, &mut canvas, *at)?;
                canvas.set_pts(source.pts());
                Ok(canvas)
            }
        }
    }
}

fn no_access() -> Error {
    Error::internal("A picture of the clip cannot be changed.")
}

/// Blurs a small NV12 picture and makes it darker, so that the one in front stands out.
fn soften(frame: &mut VideoFrame) -> Result<()> {
    let full_range = frame.color().range == recadra_ffmpeg::ColorRange::Full;
    let black = if full_range { 0 } else { 16 };
    let size = frame.size();
    // The colors have half the size, and two of them alternate in a row.
    for (plane, scale, step, radius) in [(0, 1, 1, 4), (1, 2, 2, 2)] {
        let stride = frame.stride(plane);
        let (width, height) = (size.width as usize / scale, size.height as usize / scale);
        let data = frame.plane_mut(plane).ok_or_else(no_access)?;
        for _ in 0..2 {
            for y in 0..height {
                (0..step).for_each(|c| average(data, y * stride + c, step, width, radius));
            }
            for x in 0..width * step {
                average(data, x, stride, height, radius);
            }
        }
        if plane == 0 {
            for row in data.chunks_mut(stride).take(height) {
                for v in &mut row[..width] {
                    *v = black + (v.saturating_sub(black) as u16 * 5 / 8) as u8;
                }
            }
        }
    }
    Ok(())
}

/// Replaces every value of a line with the average of the values around it. The line starts
/// at `start` and continues every `step` bytes.
fn average(data: &mut [u8], start: usize, step: usize, length: usize, radius: usize) {
    let line: Vec<u32> = (0..length).map(|i| data[start + i * step] as u32).collect();
    for i in 0..length {
        let around = &line[i.saturating_sub(radius)..(i + radius + 1).min(length)];
        let sum: u32 = around.iter().sum();
        let count = around.len() as u32;
        data[start + i * step] = ((sum + count / 2) / count) as u8;
    }
}

/// Copies a picture into a larger one with the same format. The position is even.
fn paste(top: &VideoFrame, canvas: &mut VideoFrame, (x, y): (usize, usize)) -> Result<()> {
    // For every plane, how many pixels share a byte across and a row down.
    let planes: &[(usize, usize)] = match top.format() {
        Some(PixelFormat::Nv12) => &[(1, 1), (1, 2)],
        Some(PixelFormat::Yuv420p) => &[(1, 1), (2, 2), (2, 2)],
        _ => return Err(no_access()),
    };
    let size = top.size();
    for (plane, (across, down)) in planes.iter().enumerate() {
        let (length, rows) = (size.width as usize / across, size.height as usize / down);
        let stride = canvas.stride(plane);
        let source = top.plane(plane).ok_or_else(no_access)?;
        let target = canvas.plane_mut(plane).ok_or_else(no_access)?;
        let lines = source.chunks(top.stride(plane)).take(rows);
        for (line, to) in lines.zip(target.chunks_mut(stride).skip(y / down)) {
            to[x / across..][..length].copy_from_slice(&line[..length]);
        }
    }
    Ok(())
}

/// Chooses a picture of the recording for every picture of the clip.
struct Pictures {
    start_ns: i64,
    /// Rate of the clip, which can be lower than that of the recording.
    fps: FrameRate,
    /// Half the time between two pictures of the recording, because files round times.
    tolerance_ns: i64,
    count: i64,
    next: i64,
    current: Option<VideoFrame>,
}

impl Pictures {
    /// Takes the next picture of the recording. Those of the clip that are complete with it
    /// go to `out`.
    fn push(&mut self, frame: VideoFrame, pts_ns: i64, out: &mut Vec<VideoFrame>) -> Result<()> {
        while self.next < self.count && self.time(self.next) + self.tolerance_ns < pts_ns {
            let shown = self.current.as_ref().unwrap_or(&frame).share()?;
            self.emit(shown, out);
        }
        self.current = Some(frame);
        Ok(())
    }

    /// The recording is over. The last picture stays until the end of the clip.
    fn finish(&mut self, out: &mut Vec<VideoFrame>) -> Result<()> {
        while self.next < self.count {
            let shown = self.current.as_ref().ok_or_else(no_picture)?.share()?;
            self.emit(shown, out);
        }
        Ok(())
    }

    fn emit(&mut self, mut frame: VideoFrame, out: &mut Vec<VideoFrame>) {
        frame.set_pts(self.next);
        out.push(frame);
        self.next += 1;
    }

    fn time(&self, number: i64) -> i64 {
        self.start_ns + self.fps.frame_time_ns(number)
    }

    fn is_complete(&self) -> bool {
        self.next >= self.count
    }
}

/// Puts the sound of the recording on the timeline of the clip.
struct Sound {
    encoder: AudioEncoder,
    start_ns: i64,
    /// Samples of the whole clip.
    total: i64,
    written: i64,
}

impl Sound {
    fn open(start_ns: i64, length_ns: i64) -> Result<Self> {
        Ok(Self {
            encoder: AudioEncoder::open(&AudioEncoderParams {
                codec: "aac".into(),
                sample_rate: SOUND.audio_rate,
                channels: SOUND.audio_channels,
                bit_rate: Some(SOUND_KBPS * 1000),
                options: Vec::new(),
                global_header: true,
            })?,
            start_ns,
            total: samples(length_ns),
            written: 0,
        })
    }

    fn push(&mut self, planes: &[Vec<f32>], pts_ns: i64, out: &mut Vec<Packet>) -> Result<()> {
        let length = planes.first().map_or(0, Vec::len) as i64;
        let gap = samples(pts_ns - self.start_ns) - self.written;
        let mut skip = 0;
        if self.written == 0 || gap.abs() > GAP {
            if gap > 0 {
                self.silence(gap, out)?;
            }
            skip = (-gap).max(0);
        }
        let end = length.min(skip + self.total - self.written);
        if skip < end {
            let part: Vec<&[f32]> = planes
                .iter()
                .map(|p| &p[skip as usize..end as usize])
                .collect();
            self.encoder.push(&part, out)?;
            self.written += end - skip;
        }
        Ok(())
    }

    fn silence(&mut self, length: i64, out: &mut Vec<Packet>) -> Result<()> {
        static NOTHING: [f32; 4800] = [0.0; 4800];
        let end = (self.written + length).min(self.total);
        while self.written < end {
            let now = (end - self.written).min(NOTHING.len() as i64);
            let part = &NOTHING[..now as usize];
            self.encoder
                .push(&[part; SOUND.audio_channels as usize], out)?;
            self.written += now;
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<Packet>) -> Result<()> {
        self.silence(self.total - self.written, out)?;
        self.encoder.finish(out)
    }

    fn is_complete(&self) -> bool {
        self.written >= self.total
    }
}

fn samples(ns: i64) -> i64 {
    (ns as i128 * SOUND.audio_rate as i128 / 1_000_000_000) as i64
}

const VIDEO: usize = 0;
const AUDIO: usize = 1;

/// Pieces of a clip that may wait for the encoder.
const QUEUE: usize = 16;

enum Piece {
    Picture(VideoFrame),
    Sound(Packet),
    /// Without it, nobody wants the file any more.
    End,
}

/// Encodes the pictures and writes the file, while the next ones are being prepared.
struct Writer {
    muxer: Muxer,
    video: VideoEncoder,
}

impl Writer {
    fn run(mut self, pieces: Receiver<Piece>) -> Result<()> {
        for piece in pieces {
            match piece {
                Piece::Picture(frame) => {
                    self.video.send(&frame)?;
                    self.write_pictures()?;
                }
                Piece::Sound(packet) => self.muxer.write(packet, AUDIO)?,
                Piece::End => {
                    self.video.finish()?;
                    self.write_pictures()?;
                    return self.muxer.finish();
                }
            }
        }
        Ok(())
    }

    fn write_pictures(&mut self) -> Result<()> {
        while let Some(packet) = self.video.receive()? {
            self.muxer.write(packet, VIDEO)?;
        }
        Ok(())
    }
}

/// Prepares pictures and sound for the [`Writer`].
struct Preparation {
    composers: Vec<Composer>,
    pictures: Pictures,
    /// Chosen pictures of the recording, not scaled yet.
    waiting: Vec<VideoFrame>,
    sound: Option<Sound>,
    pieces: Sender<Piece>,
}

impl Preparation {
    fn hand_over(&self, piece: Piece) -> Result<()> {
        self.pieces
            .send(piece)
            .map_err(|_| Error::internal("The clip cannot be written."))
    }

    fn sound(&mut self, planes: &[Vec<f32>], pts_ns: i64) -> Result<()> {
        let mut packets = Vec::new();
        if let Some(sound) = &mut self.sound {
            sound.push(planes, pts_ns, &mut packets)?;
        }
        packets
            .into_iter()
            .try_for_each(|packet| self.hand_over(Piece::Sound(packet)))
    }

    fn picture(&mut self, frame: VideoFrame, pts_ns: i64) -> Result<()> {
        self.pictures.push(frame, pts_ns, &mut self.waiting)?;
        while self.waiting.len() >= self.composers.len() {
            self.compose()?;
        }
        Ok(())
    }

    /// Makes one picture with every composer. They work at the same time.
    fn compose(&mut self) -> Result<()> {
        let count = self.waiting.len().min(self.composers.len());
        let batch: Vec<_> = self.waiting.drain(..count).collect();
        let composed: Vec<Result<VideoFrame>> = match &mut self.composers[..] {
            [composer] => batch.iter().map(|frame| composer.compose(frame)).collect(),
            composers => std::thread::scope(|scope| {
                let work: Vec<_> = composers
                    .iter_mut()
                    .zip(batch)
                    .map(|(composer, frame)| {
                        scope.spawn(move || {
                            work_in_background();
                            composer.compose(&frame)
                        })
                    })
                    .collect();
                work.into_iter()
                    .map(|w| w.join().unwrap_or_else(|_| Err(no_access())))
                    .collect()
            }),
        };
        composed
            .into_iter()
            .try_for_each(|frame| self.hand_over(Piece::Picture(frame?)))
    }

    fn is_complete(&self) -> bool {
        self.pictures.is_complete() && self.sound.as_ref().is_none_or(Sound::is_complete)
    }

    fn progress(&self) -> f32 {
        let done = self.pictures.next - self.waiting.len() as i64;
        done as f32 / self.pictures.count as f32
    }

    fn finish(&mut self) -> Result<()> {
        self.pictures.finish(&mut self.waiting)?;
        while !self.waiting.is_empty() {
            self.compose()?;
        }
        let mut packets = Vec::new();
        if let Some(sound) = &mut self.sound {
            sound.finish(&mut packets)?;
        }
        packets
            .into_iter()
            .map(Piece::Sound)
            .chain([Piece::End])
            .try_for_each(|piece| self.hand_over(piece))
    }
}

/// How many pictures are scaled at the same time. The rest of the computer stays free.
fn composers() -> usize {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 3).clamp(1, 6))
}

/// Encodes a part of a recording into a new file.
pub(crate) fn render(
    source: &Path,
    target: &Path,
    settings: &ClipSettings,
    encoders: &[EncoderReport],
    interrupt: Arc<Interrupt>,
    on_progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let sound = settings
        .track
        .map_or(SoundChoice::None, |n| SoundChoice::Track(n.into()));
    let mut decoder = MediaDecoder::open_with(source, SOUND, sound, 0, interrupt.clone())?;
    let facts = ClipSource::new(decoder.info())?;
    let wanted = settings.range_ns();
    let duration_ns = facts.duration_ms as i64 * 1_000_000;
    let rate = facts.rate();
    // On a picture of the recording, so that sound and picture keep their distance.
    let start_ns = rate.frame_time_ns((wanted.start as f64 * rate.as_f64() / 1e9).round() as i64);
    let length_ns = wanted.end.min(duration_ns) - start_ns;
    if length_ns <= 0 {
        return Err(Error::invalid(
            "The start of the clip is after the end of the recording.",
        ));
    }
    let fps = if settings.picture.is_vertical() {
        limited(rate, TALL_MAX_FPS)
    } else {
        rate
    };
    decoder.seek((start_ns - LEAD_NS).max(0))?;

    // The colors are only known when the first picture is there.
    let mut early = Vec::new();
    let (first, first_ns) = loop {
        match decoder.next()? {
            Decoded::Video { frame, pts_ns } => break (frame, pts_ns),
            Decoded::Audio { planes, pts_ns } => early.push((planes, pts_ns)),
            Decoded::End => return Err(no_picture()),
        }
    };
    let size = if settings.picture.is_vertical() {
        TALL
    } else {
        Size::new(first.size().width & !1, first.size().height & !1)
    };
    let quality = VideoEncoderSettings {
        codec: VideoCodec::H264,
        // A little better than a new recording, because the picture was compressed before.
        rate_control: RateControl::Quality { level: 20 },
        ..Default::default()
    };
    let format = OutputFormat {
        size,
        fps,
        color: first.color(),
    };
    let choice = candidates(encoders, &quality, format, Purpose::Recording)?;
    let (video, params) = open_video(&choice)?;
    let composer = || Composer::new(settings.picture, &first, params.pixel_format);
    let mut makers = vec![composer()?];
    if !matches!(makers[0], Composer::Keep) {
        for _ in 1..composers() {
            makers.push(composer()?);
        }
    }
    let sound = decoder
        .has_audio()
        .then(|| Sound::open(start_ns, length_ns))
        .transpose()?;
    let mut muxer = Muxer::to_file(target, "mp4")?;
    muxer.add_stream(&video.params()?, &MuxerStream::default())?;
    if let Some(sound) = &sound {
        let label = MuxerStream {
            title: None,
            is_default: true,
        };
        muxer.add_stream(&sound.encoder.params()?, &label)?;
    }
    // The table of contents goes to the front, so that the clip starts at once in browsers.
    muxer.write_header(&[], &[("movflags".into(), "+faststart".into())])?;
    let encoder = video.name().to_owned();
    let count = ((length_ns as f64 * fps.as_f64() / 1e9).round() as i64).max(1);
    let writer = Writer { muxer, video };
    std::thread::scope(|scope| {
        let (pieces, waiting) = bounded(QUEUE);
        let writer = scope.spawn(move || {
            work_in_background();
            writer.run(waiting)
        });
        let mut preparation = Preparation {
            composers: makers,
            pictures: Pictures {
                start_ns,
                fps,
                tolerance_ns: rate.frame_duration_ns() / 2,
                count,
                next: 0,
                current: None,
            },
            waiting: Vec::new(),
            sound,
            pieces,
        };
        let prepare = || {
            for (planes, pts_ns) in early {
                preparation.sound(&planes, pts_ns)?;
            }
            preparation.picture(first, first_ns)?;
            while !preparation.is_complete() {
                if interrupt.is_cancelled() {
                    return Err(Error::new(ErrorKind::Cancelled, "The clip was cancelled."));
                }
                match decoder.next()? {
                    Decoded::Video { frame, pts_ns } => preparation.picture(frame, pts_ns)?,
                    Decoded::Audio { planes, pts_ns } => preparation.sound(&planes, pts_ns)?,
                    Decoded::End => break,
                }
                on_progress(preparation.progress());
            }
            preparation.finish()
        };
        let prepared = prepare();
        drop(preparation);
        // If the writer has failed, it knows the reason.
        writer
            .join()
            .unwrap_or_else(|_| Err(Error::internal("The clip cannot be written.")))
            .and(prepared)
    })?;
    tracing::info!(encoder, pictures = count, %size, "clip created");
    Ok(())
}

/// The rate divided by a whole number, so that the time between pictures stays even.
fn limited(rate: FrameRate, most: f64) -> FrameRate {
    let divisor = (rate.as_f64() / most - 0.001).ceil().max(1.0) as u32;
    FrameRate::new(rate.num, rate.den * divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Size = Size::new(1920, 1080);

    #[test]
    fn a_vertical_part_stays_inside_the_picture() {
        let left = part(HD, TALL, 0.0);
        assert_eq!((left.x, left.y, left.size), (0, 0, Size::new(608, 1080)));
        assert_eq!(part(HD, TALL, 1.0).x, 1920 - 608);
        assert_eq!(part(HD, TALL, 0.5).x, (1920 - 608) / 2);
        // There is only room above and below in a picture that is even taller.
        let tall = part(Size::new(400, 1000), TALL, 1.0);
        assert_eq!((tall.x, tall.size.width), (0, 400));
        assert_eq!(tall.y + tall.size.height, 1000);
        // Any size and place can be used by the scaler.
        for (width, height) in [
            (1920, 1080),
            (1366, 768),
            (640, 360),
            (1080, 1920),
            (322, 242),
        ] {
            for position in [0.0, 0.33, 0.77, 1.0] {
                let picture = Size::new(width, height);
                let part = part(picture, TALL, position);
                assert!(part.x.is_multiple_of(2) && part.y.is_multiple_of(2));
                assert!(part.x + part.size.width <= width, "{part:?} of {picture}");
                assert!(part.y + part.size.height <= height, "{part:?} of {picture}");
            }
        }
    }

    #[test]
    fn the_whole_picture_fits_a_phone() {
        assert_eq!(fitting(HD, TALL), Size::new(1080, 608));
        assert_eq!(fitting(Size::new(1024, 768), TALL), Size::new(1080, 810));
        assert_eq!(fitting(TALL, TALL), TALL);
        assert_eq!(fitting(Size::new(400, 1000), TALL), Size::new(768, 1920));
    }

    fn source(fps: f64) -> ClipSource {
        ClipSource {
            duration_ms: 1000,
            size: HD,
            fps,
            tracks: Vec::new(),
        }
    }

    #[test]
    fn frame_rates_are_exact_and_not_too_high_for_phones() {
        for (stated, rate) in [
            (60.0, FrameRate::whole(60)),
            (59.940_06, FrameRate::new(60_000, 1001)),
            (29.97, FrameRate::new(30_000, 1001)),
            (30.0003, FrameRate::whole(30)),
            (24.0, FrameRate::whole(24)),
            (0.0, FrameRate::whole(30)),
        ] {
            assert_eq!(source(stated).rate(), rate, "{stated}");
        }
        for (rate, most) in [
            (60, 60.0),
            (120, 60.0),
            (144, 48.0),
            (240, 60.0),
            (30, 30.0),
        ] {
            assert_eq!(limited(FrameRate::whole(rate), 60.0).as_f64(), most);
        }
        let broadcast = FrameRate::new(60_000, 1001);
        assert_eq!(limited(broadcast, 60.0), broadcast);
    }

    #[test]
    fn a_line_is_averaged_at_its_edges_too() {
        let mut data = [0, 9, 0, 9, 90, 9, 0, 9, 0, 9];
        average(&mut data, 0, 2, 5, 1);
        assert_eq!(data, [0, 9, 30, 9, 30, 9, 30, 9, 0, 9]);
    }
}
