//! One output with its encoders.
//!
//! ```text
//! graphics thread --frames--> encoder thread --packets--> writer thread --> sink
//! audio mixer ------blocks------^
//! ```
//!
//! All queues are bounded. When encoding is too slow, new frames are dropped and
//! counted. Slow disks are absorbed by the packet queue, because packets are small.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded, never, select};
use parking_lot::{Condvar, Mutex};
use recadra_audio::{Converter, MixBlock, SAMPLE_RATE};
use recadra_core::thread::MediaPriority;
use recadra_core::{Error, ErrorKind, FrameRate, Result, Timestamp};
use recadra_ffmpeg::{
    AudioEncoder, AudioEncoderParams, CodecParams, MuxerStream, Packet, PixelFormat, VideoEncoder,
    VideoEncoderParams, VideoFrame,
};
use recadra_project::profile::AudioCodec;
use serde::Serialize;
use ts_rs::TS;

use crate::schedule::Schedule;

/// Frames that may wait for the encoder, half a second at 60 FPS.
const FRAME_QUEUE: usize = 30;

/// Longer gaps are not filled with copies of the last picture. Players then show it until the
/// next one.
const MAX_FILL: u64 = 240;

/// Packets that may wait for the sink, more than ten seconds.
const PACKET_QUEUE: usize = 4096;

/// How long to wait for the last sound after stopping before it is replaced by silence.
const AUDIO_TIMEOUT: Duration = Duration::from_secs(3);

pub struct VideoConfig {
    /// Tried in order until one can be opened.
    pub candidates: Vec<VideoEncoderParams>,
}

#[derive(Debug, Clone)]
pub struct AudioTrack {
    /// Track of the mixer.
    pub index: usize,
    pub title: String,
}

pub struct AudioConfig {
    pub codec: AudioCodec,
    pub kbps: u32,
    pub sample_rate: u32,
    pub channels: usize,
    pub tracks: Vec<AudioTrack>,
    pub blocks: Receiver<Arc<MixBlock>>,
}

pub struct SessionConfig {
    /// For logs, such as "recording".
    pub name: &'static str,
    pub video: VideoConfig,
    pub audio: Option<AudioConfig>,
}

/// A stream inside the output.
pub struct StreamInfo {
    pub params: CodecParams,
    pub label: MuxerStream,
}

/// Receives encoded packets on a thread of its own.
pub trait PacketSink: Send {
    /// Called once with all streams, video first. Setting `keyframe` asks the encoder
    /// to send a keyframe as soon as possible.
    fn start(&mut self, streams: Vec<StreamInfo>, keyframe: Arc<AtomicBool>) -> Result<()>;

    fn write(&mut self, packet: Packet, stream: usize) -> Result<()>;

    /// Called once after `start` succeeded, also when writing failed before.
    fn finish(&mut self) -> Result<()>;
}

/// How an output ended.
#[derive(Debug, Clone)]
pub enum Outcome {
    Complete,
    Failed(Error),
}

/// Measurements of a running output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SessionStatus {
    pub encoder: String,
    pub duration_ms: u64,
    pub paused: bool,
    /// Frames that were encoded.
    pub frames: u64,
    /// Frames that were left out because the encoder was too slow.
    pub dropped: u64,
    /// Frames that wait for the encoder, and the limit.
    pub queue: u32,
    pub queue_limit: u32,
    /// Average time to encode a frame.
    pub encode_ms: f32,
    /// Size of all encoded data.
    pub bytes: u64,
    /// Current bit rate of all streams together.
    pub kbps: u32,
}

#[derive(Default)]
struct Rate {
    since: Option<Instant>,
    bytes: u64,
    kbps: u32,
}

struct Shared {
    schedule: Mutex<Option<(Schedule, FrameRate)>>,
    /// All frames were pushed.
    ended: AtomicBool,
    /// Something failed, stop as soon as possible.
    abort: AtomicBool,
    keyframe: Arc<AtomicBool>,
    /// The tick after the last pushed frame.
    next_tick: AtomicU64,
    frames: AtomicU64,
    dropped: AtomicU64,
    bytes: AtomicU64,
    encode_us: AtomicU64,
    rate: Mutex<Rate>,
    outcome: Mutex<Option<Outcome>>,
    finished: Condvar,
}

impl Shared {
    fn fail(&self, error: Error) {
        self.abort.store(true, Ordering::Release);
        let mut outcome = self.outcome.lock();
        if outcome.is_none() {
            tracing::error!(error = %error.log_line(), "output failed");
            *outcome = Some(Outcome::Failed(error));
        }
    }

    fn aborted(&self) -> bool {
        self.abort.load(Ordering::Acquire)
    }
}

/// A running output. Dropping it ends the output after the last frame without waiting.
pub struct Session {
    shared: Arc<Shared>,
    frames: Sender<(VideoFrame, u64)>,
    encoder: String,
    writer: Arc<AtomicBool>,
}

/// Opens the first encoder that works.
pub(crate) fn open_video(
    candidates: &[VideoEncoderParams],
) -> Result<(VideoEncoder, VideoEncoderParams)> {
    let mut first_error = None;
    for params in candidates {
        match VideoEncoder::open(params) {
            Ok(encoder) => return Ok((encoder, params.clone())),
            Err(e) => {
                tracing::warn!(encoder = %params.codec, error = %e.log_line(), "cannot open");
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| {
        Error::new(
            ErrorKind::Encoder,
            "No video encoder is available on this computer.",
        )
    }))
}

struct AudioStage {
    config: AudioConfig,
    encoders: Vec<(AudioEncoder, Option<Converter>)>,
    /// Samples per channel that were passed on, at the rate of the mixer.
    position: i64,
}

fn open_audio(config: AudioConfig) -> Result<AudioStage> {
    let encoders = config
        .tracks
        .iter()
        .map(|_| {
            let encoder = AudioEncoder::open(&AudioEncoderParams {
                codec: config.codec.encoder().to_owned(),
                sample_rate: config.sample_rate,
                channels: config.channels as u32,
                bit_rate: config
                    .codec
                    .has_bitrate()
                    .then_some(config.kbps as u64 * 1000),
                options: Vec::new(),
                global_header: true,
            })?;
            let converter = (config.sample_rate != SAMPLE_RATE)
                .then(|| Converter::new(config.channels, config.sample_rate));
            Ok((encoder, converter))
        })
        .collect::<Result<_>>()?;
    Ok(AudioStage {
        config,
        encoders,
        position: 0,
    })
}

impl Session {
    /// Opens the encoders and the sink, so that problems are reported immediately.
    /// Nothing is encoded before [`Session::begin`].
    ///
    /// `on_end` runs once on a thread of the session after everything was written.
    pub fn open(
        config: SessionConfig,
        mut sink: Box<dyn PacketSink>,
        on_end: impl FnOnce(&Outcome) + Send + 'static,
    ) -> Result<Self> {
        let (video, params) = open_video(&config.video.candidates)?;
        let audio = config.audio.map(open_audio).transpose()?;
        let mut streams = vec![StreamInfo {
            params: video.params()?,
            label: MuxerStream::default(),
        }];
        if let Some(stage) = &audio {
            for (n, ((encoder, _), track)) in
                stage.encoders.iter().zip(&stage.config.tracks).enumerate()
            {
                let label = MuxerStream {
                    title: Some(track.title.clone()),
                    is_default: n == 0,
                };
                streams.push(StreamInfo {
                    params: encoder.params()?,
                    label,
                });
            }
        }
        let shared = Arc::new(Shared {
            schedule: Mutex::new(None),
            ended: AtomicBool::new(false),
            abort: AtomicBool::new(false),
            keyframe: Arc::new(AtomicBool::new(false)),
            next_tick: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            encode_us: AtomicU64::new(0),
            rate: Mutex::new(Rate::default()),
            outcome: Mutex::new(None),
            finished: Condvar::new(),
        });
        sink.start(streams, shared.keyframe.clone())?;
        tracing::info!(output = config.name, encoder = %params.codec, "output opened");

        let (frames, frame_queue) = bounded(FRAME_QUEUE);
        let (packets, packet_queue) = bounded(PACKET_QUEUE);
        let done = Arc::new(AtomicBool::new(false));
        let state = shared.clone();
        let encoder_name = params.codec.clone();
        std::thread::Builder::new()
            .name(format!("{} encoder", config.name))
            .spawn(move || {
                let _priority = MediaPriority::video();
                let mut encoder = Encoding {
                    shared: &state,
                    video,
                    format: params.pixel_format,
                    audio,
                    packets,
                    scratch: Vec::new(),
                    last: None,
                };
                if let Err(e) = encoder.run(&frame_queue) {
                    state.fail(e);
                }
            })?;
        let (state, finished) = (shared.clone(), done.clone());
        std::thread::Builder::new()
            .name(format!("{} writer", config.name))
            .spawn(move || {
                write_packets(&state, &packet_queue, &mut *sink);
                let outcome = state
                    .outcome
                    .lock()
                    .get_or_insert(Outcome::Complete)
                    .clone();
                on_end(&outcome);
                finished.store(true, Ordering::Release);
                // The lock makes sure that a waiting thread does not miss the signal.
                let _guard = state.outcome.lock();
                state.finished.notify_all();
            })?;
        Ok(Self {
            shared,
            frames,
            encoder: encoder_name,
            writer: done,
        })
    }

    /// Starts the output at a tick, see [`Schedule`].
    pub fn begin(&self, origin: Timestamp, fps: FrameRate, first_tick: u64) {
        let schedule = Schedule::new(origin, fps, SAMPLE_RATE, first_tick);
        *self.shared.schedule.lock() = Some((schedule, fps));
    }

    /// Hands over the picture of a tick. Returns false when it had to be dropped. Ticks
    /// before the beginning, during a pause and after the end are ignored. The last picture is
    /// repeated for ticks that are left out.
    pub fn push(&self, frame: VideoFrame, tick: u64) -> bool {
        let wanted = match &*self.shared.schedule.lock() {
            Some((schedule, _)) => schedule.frame_index(tick).is_some(),
            None => false,
        };
        if !wanted || self.shared.aborted() {
            return true;
        }
        self.shared.next_tick.store(tick + 1, Ordering::Relaxed);
        match self.frames.try_send((frame, tick)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.shared.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(TrySendError::Disconnected(_)) => true,
        }
    }

    fn change(&self, change: impl FnOnce(&mut Schedule)) {
        if let Some((schedule, _)) = &mut *self.shared.schedule.lock() {
            change(schedule);
        }
    }

    /// The frame of `tick` is the first that is left out.
    pub fn pause(&self, tick: u64) {
        self.change(|s| s.pause(tick));
    }

    /// The frame of `tick` is the first that is recorded again.
    pub fn resume(&self, tick: u64) {
        self.change(|s| s.resume(tick));
        self.request_keyframe();
    }

    /// Ends the output. No frame may be pushed afterwards. Encoding and writing finish in
    /// the background.
    pub fn stop(&self, tick: u64) {
        self.change(|s| s.stop(tick));
        self.shared.ended.store(true, Ordering::Release);
    }

    /// Ends the output because of an error outside of it.
    pub fn abort(&self, error: Error) {
        self.shared.fail(error);
    }

    pub fn request_keyframe(&self) {
        self.shared.keyframe.store(true, Ordering::Release);
    }

    /// Result, once everything was written.
    pub fn outcome(&self) -> Option<Outcome> {
        self.writer
            .load(Ordering::Acquire)
            .then(|| self.shared.outcome.lock().clone())
            .flatten()
    }

    /// Waits until everything was written.
    pub fn wait(&self, timeout: Duration) -> Option<Outcome> {
        let end = Instant::now() + timeout;
        let mut outcome = self.shared.outcome.lock();
        while !self.writer.load(Ordering::Acquire) {
            if self
                .shared
                .finished
                .wait_until(&mut outcome, end)
                .timed_out()
            {
                return None;
            }
        }
        outcome.clone()
    }

    pub fn status(&self, tick: u64) -> SessionStatus {
        let s = &self.shared;
        let (duration_ms, paused) = match &*s.schedule.lock() {
            Some((schedule, fps)) => {
                let total = schedule.total_frames();
                let frames = total.unwrap_or_else(|| schedule.frames_until(tick));
                (
                    fps.frame_time_ns(frames as i64) as u64 / 1_000_000,
                    schedule.is_paused(),
                )
            }
            None => (0, false),
        };
        let bytes = s.bytes.load(Ordering::Relaxed);
        let mut rate = s.rate.lock();
        let now = Instant::now();
        match rate.since {
            None => (rate.since, rate.bytes) = (Some(now), bytes),
            Some(since) if now - since >= Duration::from_secs(1) => {
                let bits = bytes.saturating_sub(rate.bytes) as f64 * 8.0;
                rate.kbps = (bits / (now - since).as_secs_f64() / 1000.0) as u32;
                (rate.since, rate.bytes) = (Some(now), bytes);
            }
            Some(_) => {}
        }
        SessionStatus {
            encoder: self.encoder.clone(),
            duration_ms,
            paused,
            frames: s.frames.load(Ordering::Relaxed),
            dropped: s.dropped.load(Ordering::Relaxed),
            queue: self.frames.len() as u32,
            queue_limit: FRAME_QUEUE as u32,
            encode_ms: s.encode_us.load(Ordering::Relaxed) as f32 / 1000.0,
            bytes,
            kbps: rate.kbps,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.ended.store(true, Ordering::Release);
        let mut schedule = self.shared.schedule.lock();
        match &mut *schedule {
            Some((s, _)) if !s.is_stopped() => {
                s.stop(self.shared.next_tick.load(Ordering::Relaxed));
            }
            Some(_) => {}
            // Never started. There is nothing to finish.
            None => self.shared.abort.store(true, Ordering::Release),
        }
    }
}

struct Encoding<'a> {
    shared: &'a Shared,
    video: VideoEncoder,
    format: PixelFormat,
    audio: Option<AudioStage>,
    packets: Sender<(Packet, usize)>,
    /// Buffers for converted pictures. The encoder may keep some of them for a while.
    scratch: Vec<VideoFrame>,
    /// The newest picture, and the number of the next one.
    last: Option<(VideoFrame, u64)>,
}

impl Encoding<'_> {
    fn run(&mut self, frames: &Receiver<(VideoFrame, u64)>) -> Result<()> {
        let mut blocks = self
            .audio
            .as_ref()
            .map_or_else(never, |a| a.config.blocks.clone());
        let mut stopped_at: Option<Instant> = None;
        loop {
            select! {
                recv(frames) -> message => if let Ok((frame, tick)) = message {
                    self.picture(frame, tick, frames)?;
                },
                recv(blocks) -> message => match message {
                    Ok(block) => self.sound(&block)?,
                    // The mixer ended. The rest is handled by the timeout below.
                    Err(_) => blocks = never(),
                },
                default(Duration::from_millis(50)) => {}
            }
            if self.shared.aborted() {
                return Ok(());
            }
            // The order matters: no frame is pushed after `ended` was set.
            if self.shared.ended.load(Ordering::Acquire) && frames.is_empty() {
                self.fill(self.total_frames(), frames)?;
                let since = *stopped_at.get_or_insert_with(Instant::now);
                if self.sound_complete() {
                    break;
                }
                if since.elapsed() > AUDIO_TIMEOUT {
                    tracing::warn!("the end of the sound is missing");
                    self.pad_sound()?;
                    break;
                }
            }
        }
        self.flush()
    }

    fn send(&self, packet: Packet, stream: usize) -> Result<()> {
        self.shared
            .bytes
            .fetch_add(packet.size() as u64, Ordering::Relaxed);
        // Waits while the sink is slow. The writer only ends early after a failure.
        self.packets
            .send((packet, stream))
            .map_err(|_| Error::state("The output has ended."))
    }

    /// `waiting` are the pictures after this one.
    fn picture(
        &mut self,
        frame: VideoFrame,
        tick: u64,
        waiting: &Receiver<(VideoFrame, u64)>,
    ) -> Result<()> {
        let index = match &*self.shared.schedule.lock() {
            Some((schedule, _)) => schedule.frame_index(tick),
            None => None,
        };
        let Some(index) = index else { return Ok(()) };
        self.fill(index, waiting)?;
        let start = Instant::now();
        let mut frame = if self.format == PixelFormat::Yuv420p {
            self.separate_chroma(&frame)?
        } else {
            frame
        };
        // A busy computer may render the first picture late. It is then repeated from the
        // beginning, because many programs expect picture and sound to begin together.
        let first = if self.last.is_some() { index } else { 0 };
        for number in first..=index {
            self.encode(&mut frame, number)?;
        }
        self.last = Some((frame, index + 1));
        let us = start.elapsed().as_micros() as u64 / (index - first + 1);
        let average = self.shared.encode_us.load(Ordering::Relaxed);
        self.shared
            .encode_us
            .store((average * 15 + us) / 16, Ordering::Relaxed);
        Ok(())
    }

    /// Repeats the last picture for all that are missing before `end`, so that files have a
    /// constant frame rate. An encoder that is behind has no time for that: every copy would
    /// cost a new picture.
    fn fill(&mut self, end: u64, waiting: &Receiver<(VideoFrame, u64)>) -> Result<()> {
        let Some((mut frame, next)) = self.last.take() else {
            return Ok(());
        };
        if end.saturating_sub(next) <= MAX_FILL {
            for number in next..end {
                if waiting.len() >= FRAME_QUEUE / 2 || self.shared.aborted() {
                    break;
                }
                self.encode(&mut frame, number)?;
            }
        }
        self.last = Some((frame, next.max(end)));
        Ok(())
    }

    fn encode(&mut self, frame: &mut VideoFrame, number: u64) -> Result<()> {
        // Sound comes first. It is lost when it waits for too long, and is encoded in no time.
        // Pictures always wait when the encoder is too slow for them.
        while let Some(stage) = &self.audio
            && let Ok(block) = stage.config.blocks.try_recv()
        {
            self.sound(&block)?;
        }
        frame.set_pts(number as i64);
        frame.set_keyframe(self.shared.keyframe.swap(false, Ordering::AcqRel));
        self.video.send(frame)?;
        while let Some(packet) = self.video.receive()? {
            self.send(packet, 0)?;
        }
        self.shared.frames.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Separates the interleaved chroma samples of NV12.
    fn separate_chroma(&mut self, source: &VideoFrame) -> Result<VideoFrame> {
        let size = source.size();
        self.scratch.retain(|f| f.size() == size);
        let free = self.scratch.iter().position(VideoFrame::is_writable);
        let mut target = match free {
            Some(i) => self.scratch.swap_remove(i),
            None => VideoFrame::new(PixelFormat::Yuv420p, size)?,
        };
        let missing = || Error::internal("The picture has no pixels.");
        let (width, height) = (size.width as usize, size.height as usize);
        let from = source.plane(0).ok_or_else(missing)?;
        let (stride, to_stride) = (source.stride(0), target.stride(0));
        let to = target.plane_mut(0).ok_or_else(missing)?;
        for (a, b) in from
            .chunks(stride)
            .zip(to.chunks_mut(to_stride))
            .take(height)
        {
            b[..width].copy_from_slice(&a[..width]);
        }
        let from = source.plane(1).ok_or_else(missing)?;
        let stride = source.stride(1);
        for plane in 0..2 {
            let to_stride = target.stride(plane + 1);
            let to = target.plane_mut(plane + 1).ok_or_else(missing)?;
            for (a, b) in from
                .chunks(stride)
                .zip(to.chunks_mut(to_stride))
                .take(height / 2)
            {
                for (pair, out) in a[..width].chunks_exact(2).zip(&mut b[..width / 2]) {
                    *out = pair[plane];
                }
            }
        }
        target.set_color(source.color());
        // One reference stays here, so the buffer is used again when the encoder is done.
        self.scratch.push(target.share()?);
        Ok(target)
    }

    fn sound(&mut self, block: &MixBlock) -> Result<()> {
        let Some(stage) = &mut self.audio else {
            return Ok(());
        };
        let len = block
            .tracks
            .first()
            .and_then(|t| t.first())
            .map_or(0, Vec::len);
        let pieces = match &*self.shared.schedule.lock() {
            Some((schedule, _)) => schedule.pieces(block.time, len),
            None => return Ok(()),
        };
        let mut packets = Vec::new();
        for piece in pieces {
            let missing = piece.position - stage.position;
            if missing > 0 {
                // The mixer left out blocks, for example after the computer slept.
                stage.silence(missing as usize, &mut packets)?;
            }
            // Never write the same moment twice.
            let skip = (-missing).clamp(0, piece.len as i64) as usize;
            let (from, to) = (piece.offset + skip, piece.offset + piece.len);
            if from < to {
                stage.push(&mut packets, |track| {
                    block.tracks[track]
                        .iter()
                        .map(|plane| &plane[from..to])
                        .collect()
                })?;
                stage.position += (to - from) as i64;
            }
        }
        for (packet, stream) in packets {
            self.send(packet, stream)?;
        }
        Ok(())
    }

    /// All pictures of an output that was stopped. Zero before that.
    fn total_frames(&self) -> u64 {
        let schedule = self.shared.schedule.lock();
        let total = schedule.as_ref().and_then(|(s, _)| s.total_frames());
        total.unwrap_or(0)
    }

    fn total_samples(&self) -> i64 {
        match &*self.shared.schedule.lock() {
            Some((schedule, _)) => schedule.total_samples().unwrap_or(i64::MAX),
            None => 0,
        }
    }

    fn sound_complete(&self) -> bool {
        self.audio
            .as_ref()
            .is_none_or(|a| a.position >= self.total_samples())
    }

    fn pad_sound(&mut self) -> Result<()> {
        let total = self.total_samples();
        let mut packets = Vec::new();
        if let Some(stage) = &mut self.audio {
            stage.silence((total - stage.position).max(0) as usize, &mut packets)?;
        }
        for (packet, stream) in packets {
            self.send(packet, stream)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.video.finish()?;
        while let Some(packet) = self.video.receive()? {
            self.send(packet, 0)?;
        }
        let mut packets = Vec::new();
        if let Some(stage) = &mut self.audio {
            for (n, (encoder, _)) in stage.encoders.iter_mut().enumerate() {
                let mut out = Vec::new();
                encoder.finish(&mut out)?;
                packets.extend(out.into_iter().map(|p| (p, n + 1)));
            }
        }
        for (packet, stream) in packets {
            self.send(packet, stream)?;
        }
        Ok(())
    }
}

impl AudioStage {
    /// Encodes one piece of sound for every track.
    fn push<'b>(
        &mut self,
        packets: &mut Vec<(Packet, usize)>,
        planes: impl Fn(usize) -> Vec<&'b [f32]>,
    ) -> Result<()> {
        for (n, ((encoder, converter), track)) in self
            .encoders
            .iter_mut()
            .zip(&self.config.tracks)
            .enumerate()
        {
            let planes = planes(track.index);
            let mut out = Vec::new();
            match converter {
                None => encoder.push(&planes, &mut out)?,
                Some(converter) => {
                    let input: Vec<Vec<f32>> = planes.iter().map(|p| p.to_vec()).collect();
                    let mut converted = vec![Vec::new(); input.len()];
                    converter.process(&input, &mut converted);
                    let converted: Vec<&[f32]> = converted.iter().map(Vec::as_slice).collect();
                    encoder.push(&converted, &mut out)?;
                }
            }
            packets.extend(out.into_iter().map(|p| (p, n + 1)));
        }
        Ok(())
    }

    fn silence(&mut self, samples: usize, packets: &mut Vec<(Packet, usize)>) -> Result<()> {
        let zeros = vec![0.0f32; 4800];
        let channels = self.config.channels;
        let mut left = samples;
        while left > 0 {
            let n = left.min(zeros.len());
            self.push(packets, |_| vec![&zeros[..n]; channels])?;
            left -= n;
        }
        self.position += samples as i64;
        Ok(())
    }
}

fn write_packets(shared: &Shared, packets: &Receiver<(Packet, usize)>, sink: &mut dyn PacketSink) {
    // Ends when the encoder thread is done and all packets were taken.
    for (packet, stream) in packets {
        if let Err(e) = sink.write(packet, stream) {
            shared.fail(e);
            break;
        }
    }
    if let Err(e) = sink.finish() {
        shared.fail(e);
    }
}
