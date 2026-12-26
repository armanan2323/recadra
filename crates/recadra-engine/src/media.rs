//! Plays video and audio files.
//!
//! A thread decodes ahead. Pictures wait in a queue until their time has come, sound goes
//! into a [`Timeline`] that the mixer reads. Both follow the same clock.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use recadra_audio::{SAMPLE_RATE, Timeline};
use recadra_core::{Context, Error, InputStatus, Result, Timestamp, now};
use recadra_ffmpeg::{
    ColorRange, ColorSpace, Decoded, Interrupt, MediaDecoder, MediaDecoderOptions, PixelFormat,
    VideoFrame,
};
use recadra_scenes::MediaSettings;
use recadra_video::{FramePixels, FrameUploader, Gpu, Picture, Renderer, YuvFormat, YuvSpace};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How far to decode ahead.
const AHEAD_NS: i64 = 600_000_000;

/// Memory for waiting pictures, which shortens the time ahead for large videos.
const MAX_QUEUE_BYTES: usize = 256 << 20;

/// Time between decoding the first picture and showing it.
const PREROLL_NS: i64 = 60_000_000;

/// When decoding falls behind by more than this, playback pauses for a moment.
const MAX_LATE_NS: i64 = 300_000_000;

/// Deviation of sound timestamps that counts as a gap and not as rounding.
const AUDIO_GAP_NS: i64 = 20_000_000;

/// Files shorter than this are not repeated more often than that.
const MIN_LOOP_NS: i64 = 100_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "action", rename_all = "snake_case")]
#[ts(export)]
pub enum MediaControl {
    Play,
    Pause,
    /// Plays from the beginning.
    Restart,
    /// Pauses at the beginning.
    Stop,
    Seek {
        position_ms: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MediaPhase {
    Playing,
    Paused,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MediaStatus {
    pub phase: MediaPhase,
    pub position_ms: u32,
    pub duration_ms: u32,
    pub has_video: bool,
    pub has_audio: bool,
}

struct Control {
    stop: bool,
    playing: bool,
    /// Position to continue from, not handled by the decoder thread yet.
    seek: Option<i64>,
    /// While paused, one picture is decoded to show the new position.
    show_one: bool,
    /// Media time of position zero. Unknown until the first piece was decoded.
    base: Option<Timestamp>,
    /// Position while there is no base.
    position: i64,
    /// Length of the content, once everything was decoded.
    end: Option<i64>,
    frames: VecDeque<(Timestamp, VideoFrame)>,
    queued_bytes: usize,
    /// When the newest output frame is shown, or any earlier one.
    frame_time: Timestamp,
    failed: Option<Error>,
    looping: bool,
}

struct Shared {
    control: Mutex<Control>,
    changed: Condvar,
    interrupt: Arc<Interrupt>,
    timeline: Arc<Timeline>,
    /// Duration of an output frame.
    interval_ns: i64,
}

impl Control {
    fn clear_frames(&mut self) {
        self.frames.clear();
        self.queued_bytes = 0;
    }

    fn position_at(&self, time: Timestamp) -> i64 {
        match self.base {
            Some(base) => (time - base).max(0),
            None => self.position,
        }
    }

    fn go_to(&mut self, position: i64) {
        self.seek = Some(position);
        self.show_one = true;
        self.position = position;
        self.base = None;
        self.end = None;
        self.clear_frames();
    }
}

pub struct MediaInput {
    shared: Arc<Shared>,
    uploader: FrameUploader,
    picture: Option<Picture>,
    duration_ns: i64,
    has_video: bool,
    has_audio: bool,
    /// Continue when the source is shown again.
    resume: bool,
}

fn frame_bytes(frame: &VideoFrame) -> usize {
    let size = frame.size();
    let bytes = if frame.format() == Some(PixelFormat::Bgra) {
        8
    } else {
        3
    };
    size.width as usize * size.height as usize * bytes / 2
}

impl MediaInput {
    /// Opens a file and starts playing. Reads from the disk, so it must not run on the
    /// graphics thread. `frames` is the time of any output frame and the duration of one.
    pub fn open(
        settings: &MediaSettings,
        timeline: Arc<Timeline>,
        (frame_time, interval_ns): (Timestamp, i64),
    ) -> Result<Self> {
        if settings.path.is_empty() {
            return Err(Error::invalid(
                "Choose a media file in the source's properties.",
            ));
        }
        let path = PathBuf::from(&settings.path);
        std::fs::metadata(&path)
            .context("The media file could not be opened. Choose the file again if it moved.")?;
        let options = MediaDecoderOptions {
            audio_rate: SAMPLE_RATE,
            audio_channels: timeline.channels() as u32,
        };
        let interrupt = Interrupt::new();
        let decoder = MediaDecoder::open(&path, options, interrupt.clone())?;
        let duration_ns = decoder.info().duration_ms as i64 * 1_000_000;
        let (has_video, has_audio) = (decoder.has_video(), decoder.has_audio());
        timeline.reset();
        let shared = Arc::new(Shared {
            control: Mutex::new(Control {
                stop: false,
                playing: true,
                seek: None,
                show_one: false,
                base: None,
                position: 0,
                end: None,
                frames: VecDeque::new(),
                queued_bytes: 0,
                frame_time,
                failed: None,
                looping: settings.looping,
            }),
            changed: Condvar::new(),
            interrupt,
            timeline,
            interval_ns: interval_ns.max(1),
        });
        let state = shared.clone();
        std::thread::Builder::new()
            .name("media decoder".into())
            .spawn(move || {
                let fps = decoder.info().video().map_or(0.0, |v| v.fps);
                let frame_ns = if fps > 1.0 {
                    (1e9 / fps) as i64
                } else {
                    40_000_000
                };
                let mut player = Player {
                    shared: &state,
                    decoder,
                    target: 0,
                    before: None,
                    content_end: 0,
                    sound: None,
                    frame_ns,
                };
                if let Err(e) = player.run()
                    && !state.interrupt.is_cancelled()
                {
                    tracing::warn!(error = %e.log_line(), "media playback failed");
                    state.control.lock().failed = Some(e);
                }
            })?;
        Ok(Self {
            shared,
            uploader: FrameUploader::default(),
            picture: None,
            duration_ns,
            has_video,
            has_audio,
            resume: false,
        })
    }

    pub fn set_looping(&self, looping: bool) {
        self.shared.control.lock().looping = looping;
        self.shared.changed.notify_all();
    }

    pub fn control(&self, action: MediaControl) {
        let mut c = self.shared.control.lock();
        let position = c.position_at(now());
        match action {
            MediaControl::Play if !c.playing => {
                c.playing = true;
                let ended = c.end.is_some_and(|end| position >= end);
                c.go_to(if ended { 0 } else { position });
            }
            MediaControl::Play => {
                if c.end.is_some_and(|end| position >= end) {
                    c.go_to(0);
                }
            }
            MediaControl::Pause => {
                if c.playing {
                    c.playing = false;
                    c.show_one = false;
                    let end = c.end;
                    c.position = end.map_or(position, |e| position.min(e));
                    c.base = None;
                    c.clear_frames();
                }
            }
            MediaControl::Restart => {
                c.playing = true;
                c.go_to(0);
            }
            MediaControl::Stop => {
                c.playing = false;
                c.go_to(0);
            }
            MediaControl::Seek { position_ms } => {
                let limit = if self.duration_ns > 0 {
                    self.duration_ns
                } else {
                    i64::MAX
                };
                c.go_to((position_ms as i64 * 1_000_000).min(limit));
            }
        }
        if c.base.is_none() {
            // Nothing that was decoded before may be heard any more.
            self.shared.timeline.reset();
        }
        self.shared.changed.notify_all();
    }

    /// The source is not part of the shown scene any more.
    pub fn hide(&mut self) {
        self.resume = self.shared.control.lock().playing;
        self.control(MediaControl::Pause);
    }

    /// The source is shown again.
    pub fn show(&mut self, restart: bool) {
        if restart {
            self.picture = None;
            self.control(MediaControl::Restart);
        } else if std::mem::take(&mut self.resume) {
            self.control(MediaControl::Play);
        }
    }

    pub fn media_status(&self) -> MediaStatus {
        let c = self.shared.control.lock();
        let position = c.position_at(now());
        let ended = c.end.is_some_and(|end| position >= end);
        let length = c.end.unwrap_or(self.duration_ns).max(self.duration_ns);
        let ms = |ns: i64| (ns / 1_000_000).clamp(0, u32::MAX as i64) as u32;
        MediaStatus {
            phase: match (ended, c.playing) {
                (true, _) => MediaPhase::Ended,
                (false, true) => MediaPhase::Playing,
                (false, false) => MediaPhase::Paused,
            },
            position_ms: ms(if length > 0 {
                position.min(length)
            } else {
                position
            }),
            duration_ms: ms(length),
            has_video: self.has_video,
            has_audio: self.has_audio,
        }
    }
}

impl Drop for MediaInput {
    fn drop(&mut self) {
        self.shared.interrupt.cancel();
        self.shared.control.lock().stop = true;
        self.shared.changed.notify_all();
        // The thread ends on its own. Waiting would delay the graphics thread.
        self.shared.timeline.reset();
    }
}

fn yuv_format(frame: &VideoFrame) -> YuvFormat {
    let color = frame.color();
    let space = match color.space {
        ColorSpace::Bt601 => YuvSpace::Bt601,
        _ => YuvSpace::Bt709,
    };
    YuvFormat {
        space,
        full_range: color.range == ColorRange::Full,
    }
}

impl MediaInput {
    /// Returns the picture for an output frame that is shown at `time`. The exact time of
    /// the frame keeps the distance to the sound the same on a busy computer.
    pub fn poll(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        time: Timestamp,
    ) -> Result<Option<Picture>> {
        let mut newest = None;
        {
            let mut c = self.shared.control.lock();
            if let Some(error) = c.failed.take() {
                return Err(error);
            }
            c.frame_time = time;
            while c.frames.front().is_some_and(|(due, _)| *due <= time) {
                newest = c.frames.pop_front();
                if let Some((_, frame)) = &newest {
                    c.queued_bytes = c.queued_bytes.saturating_sub(frame_bytes(frame));
                }
            }
        }
        if let Some((_, frame)) = newest {
            self.shared.changed.notify_all();
            let missing = || Error::internal("A decoded picture has no pixels.");
            let plane = |n| frame.plane(n).ok_or_else(missing);
            let pixels = if frame.format() == Some(PixelFormat::Bgra) {
                FramePixels::Bgra {
                    data: plane(0)?,
                    stride: frame.stride(0),
                    opaque: false,
                }
            } else {
                FramePixels::Nv12 {
                    luma: plane(0)?,
                    luma_stride: frame.stride(0),
                    chroma: plane(1)?,
                    chroma_stride: frame.stride(1),
                    format: yuv_format(&frame),
                }
            };
            let picture = self.uploader.upload(gpu, renderer, frame.size(), &pixels)?;
            self.picture = Some(picture);
        }
        Ok(self.picture.clone())
    }

    pub fn status(&self) -> InputStatus {
        if self.has_video && self.picture.is_none() {
            InputStatus::Starting
        } else {
            InputStatus::Live
        }
    }
}

/// State of the decoder thread.
struct Player<'a> {
    shared: &'a Shared,
    decoder: MediaDecoder,
    /// Everything before this position is skipped after seeking.
    target: i64,
    /// The newest picture that ends before the target. It is shown when no other picture
    /// covers the target, for example after seeking to the end.
    before: Option<VideoFrame>,
    /// Where the longest stream ended so far.
    content_end: i64,
    /// Position at which the next sound is expected.
    sound: Option<i64>,
    /// Duration of a picture.
    frame_ns: i64,
}

enum Step {
    Decode,
    Seek(i64),
    Stop,
}

impl Player<'_> {
    fn run(&mut self) -> Result<()> {
        loop {
            match self.next_step() {
                Step::Stop => return Ok(()),
                Step::Seek(position) => {
                    self.decoder.seek(position)?;
                    (self.target, self.sound, self.before) = (position, None, None);
                }
                Step::Decode => match self.decoder.next()? {
                    Decoded::Video { frame, pts_ns } => self.picture(frame, pts_ns),
                    Decoded::Audio { planes, pts_ns } => self.sound(&planes, pts_ns),
                    Decoded::End => self.end()?,
                },
            }
        }
    }

    /// Waits until there is something to do.
    fn next_step(&self) -> Step {
        let mut c = self.shared.control.lock();
        loop {
            if c.stop {
                return Step::Stop;
            }
            if let Some(position) = c.seek.take() {
                return Step::Seek(position);
            }
            let paused = !c.playing && !(c.show_one && self.decoder.has_video());
            if c.end.is_some() || paused {
                self.shared.changed.wait(&mut c);
                continue;
            }
            let ahead = c
                .frames
                .back()
                .is_some_and(|(due, _)| *due - now() > AHEAD_NS)
                || self.sound_ahead(&c) > AHEAD_NS;
            let full = c.queued_bytes > MAX_QUEUE_BYTES && c.frames.len() > 8;
            if ahead || full {
                self.shared
                    .changed
                    .wait_for(&mut c, Duration::from_millis(20));
                continue;
            }
            return Step::Decode;
        }
    }

    fn sound_ahead(&self, c: &Control) -> i64 {
        match (self.sound, c.base) {
            (Some(position), Some(base)) => base.offset_ns(position) - now(),
            _ => 0,
        }
    }

    /// Time of position zero. Playback starts when the first piece is decoded.
    fn base(&self, c: &mut Control) -> Timestamp {
        if let Some(base) = c.base {
            return base;
        }
        // Pictures become due in the middle between two output frames. Small timing
        // errors can then never skip or repeat a picture.
        let interval = self.shared.interval_ns;
        let wait = now().offset_ns(PREROLL_NS) - c.frame_time;
        let frames = wait.div_euclid(interval) + 1;
        let start = c.frame_time.offset_ns(frames * interval - interval / 2);
        let base = start.offset_ns(-self.target);
        c.base = Some(base);
        base
    }

    fn picture(&mut self, frame: VideoFrame, pts: i64) {
        self.content_end = self.content_end.max(pts + self.frame_ns);
        if pts + self.frame_ns <= self.target {
            self.before = Some(frame);
            return;
        }
        if let Some(before) = self.before.take()
            && pts > self.target
        {
            self.show(before, self.target);
        }
        self.show(frame, pts);
    }

    fn show(&mut self, frame: VideoFrame, pts: i64) {
        let mut c = self.shared.control.lock();
        if c.seek.is_some() || (!c.playing && !c.show_one) {
            return;
        }
        c.queued_bytes += frame_bytes(&frame);
        if !c.playing {
            c.frames.push_back((now(), frame));
            c.show_one = false;
            return;
        }
        let base = self.base(&mut c);
        let due = base.offset_ns(pts);
        let late = now() - due;
        if late > MAX_LATE_NS {
            tracing::debug!(
                late_ms = late / 1_000_000,
                "media decoding is too slow, waiting"
            );
            c.base = Some(base.offset_ns(late + PREROLL_NS));
            self.sound = None;
        }
        let due = self.base(&mut c).offset_ns(pts);
        c.frames.push_back((due, frame));
    }

    fn sound(&mut self, planes: &[Vec<f32>], pts: i64) {
        let len = planes.first().map_or(0, Vec::len);
        let ns = |samples: usize| samples as i64 * 1_000_000_000 / SAMPLE_RATE as i64;
        let end = pts + ns(len);
        self.content_end = self.content_end.max(end);
        let mut c = self.shared.control.lock();
        if end <= self.target || c.seek.is_some() || !c.playing {
            return;
        }
        // Cut to the sample after seeking.
        let skip = ((self.target - pts).max(0) * SAMPLE_RATE as i64 / 1_000_000_000) as usize;
        let start = pts + ns(skip);
        // Pictures are shown with the output frame that follows half an interval later.
        let time = self
            .base(&mut c)
            .offset_ns(start + self.shared.interval_ns / 2);
        let follows = self
            .sound
            .is_some_and(|expected| (start - expected).abs() < AUDIO_GAP_NS);
        self.shared
            .timeline
            .push((!follows).then_some(time), len - skip, |channel, i| {
                planes.get(channel).map_or(0.0, |p| p[skip + i])
            });
        // Rounding of timestamps must not add up.
        self.sound = Some(self.sound.filter(|_| follows).unwrap_or(start) + ns(len - skip));
    }

    fn end(&mut self) -> Result<()> {
        if let Some(before) = self.before.take() {
            self.show(before, self.target);
        }
        let info_ns = self.decoder.info().duration_ms as i64 * 1_000_000;
        let length = self.content_end.max(info_ns);
        let mut c = self.shared.control.lock();
        if c.seek.is_some() {
            return Ok(());
        }
        if c.looping && c.playing {
            let length = length.max(MIN_LOOP_NS);
            c.base = c.base.map(|b| b.offset_ns(length));
            drop(c);
            self.decoder.seek(0)?;
            (self.target, self.sound) = (0, None);
        } else {
            c.end = Some(length);
        }
        Ok(())
    }
}
