//! A clip with a flash and a beep at the same moments, and tools to find them again.

#![allow(dead_code, reason = "not every test program uses all helpers")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded};
use recadra_audio::MixBlock;
use recadra_core::{FrameRate, Size, Timestamp};
use recadra_encoding::session::PacketSink;
use recadra_encoding::*;
use recadra_ffmpeg::*;
use recadra_project::profile::{AudioCodec, Container, VideoEncoderSettings};

pub const SIZE: Size = Size::new(640, 360);

/// Ticks between two flashes.
pub const PERIOD: u64 = 20;
/// Time for a busy computer to take a block of sound.
const PATIENCE: Duration = Duration::from_secs(20);

pub fn setup() {
    load(&SearchPaths::default()).expect("run scripts/fetch-ffmpeg.ps1 before the tests");
}

pub struct Clip {
    pub fps: FrameRate,
    pub origin: Timestamp,
    blocks: Sender<Arc<MixBlock>>,
    next_block: i64,
    pictures: [VideoFrame; 2],
}

impl Clip {
    pub fn new(fps: FrameRate, size: Size) -> (Self, Receiver<Arc<MixBlock>>) {
        let (blocks, receiver) = bounded(200);
        // Any moment that is not a multiple of a block.
        let origin = Timestamp(7_003_456_789);
        let next_block = origin.as_ns() / 10_000_000 - 2;
        let pictures = [picture(40, size), picture(200, size)];
        (
            Self {
                fps,
                origin,
                blocks,
                next_block,
                pictures,
            },
            receiver,
        )
    }

    /// Sends the picture of one tick and all sound up to that moment.
    pub fn play(&mut self, session: &Session, tick: u64) {
        let end = self.origin.as_ns() + self.fps.frame_time_ns(tick as i64);
        if let Err(e) = self.sound(end, PATIENCE) {
            panic!("tick {tick}: {e}, the session: {:?}", session.outcome());
        }
        while session.status(tick).queue > 20 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let picture = &self.pictures[tick.is_multiple_of(PERIOD) as usize];
        assert!(
            session.push(picture.share().unwrap(), tick),
            "a frame was dropped"
        );
    }

    /// Sends the picture of one tick without any sound.
    pub fn picture_only(&mut self, session: &Session, tick: u64) {
        while session.outcome().is_none() && session.status(tick).queue > 20 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let picture = &self.pictures[tick.is_multiple_of(PERIOD) as usize];
        assert!(
            session.push(picture.share().unwrap(), tick),
            "a frame was dropped"
        );
    }

    pub fn any_picture(&self) -> VideoFrame {
        self.pictures[0].share().unwrap()
    }

    pub fn sound_until(&mut self, end: i64) {
        self.sound(end, PATIENCE).expect("nobody takes the sound");
    }

    /// Stops the session while the sound continues, as in the application. A session leaves
    /// as soon as it has everything up to its end, so nobody may take the last blocks.
    pub fn stop(&mut self, session: &Session, tick: u64) {
        session.stop(tick);
        let end = self.origin.as_ns() + self.fps.frame_time_ns(tick as i64);
        let _ = self.sound(end + 500_000_000, PATIENCE);
    }

    /// Like `sound_until`, for a receiver that may be gone.
    pub fn try_sound_until(&mut self, end: i64) {
        let _ = self.sound(end, Duration::ZERO);
    }

    fn sound(&mut self, end: i64, wait: Duration) -> std::result::Result<(), String> {
        let mut result = Ok(());
        while self.next_block * 10_000_000 < end {
            let start = self.next_block * 480;
            let beat = PERIOD as i64 * self.fps.den as i64 * 48_000;
            let origin = self.origin.as_ns() as i128 * 48_000 / 1_000_000_000;
            let plane: Vec<f32> = (0..480)
                .map(|i| {
                    let t = (start + i) - origin as i64;
                    // Samples since the last flash.
                    let phase = (t * self.fps.num as i64).rem_euclid(beat) / self.fps.num as i64;
                    if phase < 960 {
                        (phase as f32 * 0.13).cos() * 0.7
                    } else {
                        0.0
                    }
                })
                .collect();
            // The second track has half the volume, so tracks can be told apart.
            let quiet: Vec<f32> = plane.iter().map(|v| v * 0.5).collect();
            let block = MixBlock {
                time: Timestamp(self.next_block * 10_000_000),
                tracks: vec![vec![plane.clone(), plane], vec![quiet.clone(), quiet]],
            };
            let sent = self.blocks.send_timeout(Arc::new(block), wait);
            result = result.and(sent.map_err(|e| e.to_string()));
            if result.is_err() && !wait.is_zero() {
                break;
            }
            self.next_block += 1;
        }
        result
    }
}

pub fn picture(luma: u8, size: Size) -> VideoFrame {
    let mut frame = VideoFrame::new(PixelFormat::Nv12, size).unwrap();
    let stride = frame.stride(0);
    for (y, row) in frame.plane_mut(0).unwrap().chunks_mut(stride).enumerate() {
        // Some texture, so that rate control has something to do.
        for (x, v) in row.iter_mut().enumerate() {
            *v = luma + ((x / 8 + y / 8) % 2 * 12) as u8;
        }
    }
    // Different values for U and V show mixed up planes.
    for pair in frame.plane_mut(1).unwrap().chunks_exact_mut(2) {
        pair.copy_from_slice(&[100, 160]);
    }
    frame.set_color(ColorInfo::default());
    frame
}

pub fn video_config(encoders: &[&str], fps: FrameRate, size: Size) -> VideoConfig {
    let format = OutputFormat {
        size,
        fps,
        color: ColorInfo::default(),
    };
    let candidates = encoders
        .iter()
        .map(|id| {
            let info = find_encoder(id).unwrap();
            let settings = VideoEncoderSettings::default();
            video_params(info, &settings, format, Purpose::Recording, false)
        })
        .collect();
    VideoConfig { candidates }
}

pub fn audio_config(
    codec: AudioCodec,
    sample_rate: u32,
    blocks: Receiver<Arc<MixBlock>>,
) -> AudioConfig {
    let track = |index: usize, title: &str| AudioTrack {
        index,
        title: title.into(),
    };
    AudioConfig {
        codec,
        kbps: 192,
        sample_rate,
        channels: 2,
        tracks: vec![track(0, "Main"), track(1, "Quiet")],
        blocks,
    }
}

pub fn file_sink(path: &Path, container: Container) -> FileSink {
    let limits = DiskLimits {
        warn_mb: 1,
        stop_mb: 0,
    };
    FileSink::new(FileSinkConfig {
        path: path.into(),
        container,
        limits,
    })
}

pub fn open(
    video: VideoConfig,
    audio: Option<AudioConfig>,
    sink: impl PacketSink + 'static,
) -> recadra_core::Result<Session> {
    Session::open(
        SessionConfig {
            name: "test",
            video,
            audio,
        },
        Box::new(sink),
        |_| {},
    )
}

pub fn finish(session: &Session) {
    match session
        .wait(Duration::from_secs(60))
        .expect("the output did not end")
    {
        Outcome::Complete => {}
        Outcome::Failed(e) => panic!("{}", e.log_line()),
    }
}

/// Waits until something is the case, for as long as a busy computer may need.
pub fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Repeats a measurement of times while other programs slow the computer down.
///
/// `run` also returns how many frames the engine finished too late. It repeats the
/// previous picture for them, which is right for a recording but not measurable here.
pub fn undisturbed(run: impl Fn() -> (Found, u64)) -> Found {
    for _ in 0..8 {
        let (found, late) = run();
        if late == 0 {
            return found;
        }
        println!("{late} frames were late, measuring again");
    }
    panic!("the computer is too busy for this test");
}

#[derive(Debug, Default)]
pub struct Found {
    pub frames: usize,
    /// Times of bright frames in milliseconds.
    pub flashes: Vec<f64>,
    /// Beginnings of beeps in milliseconds.
    pub beeps: Vec<f64>,
    pub peak: f32,
    pub sound_ms: f64,
    pub chroma: (u8, u8),
}

/// Decodes a file completely and finds the flashes and beeps.
pub fn analyse(path: &Path) -> Found {
    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(path, options, Interrupt::new()).unwrap();
    let mut found = Found::default();
    let mut samples: Vec<f32> = Vec::new();
    let mut start = 0.0;
    loop {
        match decoder.next().unwrap() {
            Decoded::Video { frame, pts_ns } => {
                let middle = frame.stride(0) * (frame.size().height as usize / 2);
                if frame.plane(0).unwrap()[middle + 100] > 130 {
                    found.flashes.push(pts_ns as f64 / 1e6);
                }
                let c = frame.plane(1).unwrap();
                found.chroma = (c[200], c[201]);
                found.frames += 1;
            }
            Decoded::Audio { planes, pts_ns } => {
                if samples.is_empty() {
                    start = pts_ns as f64 / 1e6;
                }
                samples.extend_from_slice(&planes[0]);
            }
            Decoded::End => break,
        }
    }
    found.peak = samples.iter().fold(0.0, |m, v| m.max(v.abs()));
    let mut quiet = 10_000;
    for (i, v) in samples.iter().enumerate() {
        if v.abs() > found.peak * 0.5 {
            if quiet > 2_000 {
                found.beeps.push(start + i as f64 / 48.0);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    found.sound_ms = start + samples.len() as f64 / 48.0;
    found
}

/// Every flash has a beep at the same time.
pub fn assert_in_sync(found: &Found, tolerance_ms: f64) {
    assert_eq!(found.flashes.len(), found.beeps.len(), "{found:?}");
    assert!(!found.flashes.is_empty());
    for (flash, beep) in found.flashes.iter().zip(&found.beeps) {
        assert!((flash - beep).abs() <= tolerance_ms, "{found:#?}");
    }
}

pub fn temp(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    (dir, path)
}
