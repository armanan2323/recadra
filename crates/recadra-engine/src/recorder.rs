//! Records the program output into files.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use recadra_core::{Context, Error, RecordingId, Result};
use recadra_encoding::detect::candidates;
use recadra_encoding::{
    DiskLimits, EncoderReport, FileSink, FileSinkConfig, FileState, Outcome, OutputFormat,
    PacketSink, Purpose, SessionStatus, find_encoder,
};
use recadra_ffmpeg::container_supports;
use recadra_project::{
    Container, FilenameContext, FilenameTemplate, RecordingEntry, RecordingSettings,
    RecordingState, RecordingVideo, default_recordings_dir, unique_path,
};
use serde::Serialize;
use time::OffsetDateTime;
use ts_rs::TS;

use crate::engine::{AudioSpec, Engine, Output, OutputRequest};
use crate::graphics::Screenshot;
use crate::runner::{Runner, Slot};

pub struct RecordingRequest {
    pub settings: RecordingSettings,
    /// Names for the file name pattern.
    pub scene: String,
    pub profile: String,
    pub limits: DiskLimits,
    /// Which encoders work on this computer.
    pub encoders: Vec<EncoderReport>,
}

#[derive(Debug, Clone)]
pub enum RecordingEvent {
    Started(RecordingEntry),
    /// Everything that could be written is in the file.
    Ended {
        entry: RecordingEntry,
        error: Option<Error>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RecorderPhase {
    Idle,
    /// Encoders and the file are being opened.
    Starting,
    Recording,
    Paused,
    /// The last pictures are being written.
    Finishing,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RecorderStatus {
    pub phase: RecorderPhase,
    pub recording: Option<RecordingStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RecordingStatus {
    pub id: RecordingId,
    pub path: String,
    pub output: SessionStatus,
    /// Free space on the drive. Zero while it is unknown.
    pub free_bytes: u64,
    pub low_space: bool,
}

struct Active {
    file: Arc<FileState>,
    entry: RecordingEntry,
}

/// Makes one recording at a time.
pub struct Recorder {
    engine: Arc<Engine>,
    runner: Arc<Runner<Active>>,
    on_event: Arc<dyn Fn(RecordingEvent) + Send + Sync>,
}

/// The folder for new recordings and screenshots.
pub fn recordings_folder(settings: &RecordingSettings) -> Result<PathBuf> {
    if settings.directory.is_empty() {
        default_recordings_dir()
    } else {
        Ok(PathBuf::from(&settings.directory))
    }
}

pub(crate) fn local_time() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// Path for a new video. Its name follows the pattern of the user after a prefix.
pub(crate) fn new_file(
    request: &RecordingRequest,
    time: OffsetDateTime,
    format: OutputFormat,
    container: Container,
    prefix: &str,
) -> Result<PathBuf> {
    let settings = &request.settings;
    let name = FilenameTemplate::parse(&settings.filename)?.render(&FilenameContext {
        time,
        scene: request.scene.clone(),
        profile: request.profile.clone(),
        size: format.size,
        fps: format.fps,
    });
    Ok(unique_path(
        &recordings_folder(settings)?,
        &format!("{prefix}{name}"),
        container.extension(),
    ))
}

/// Starts an output with the picture and the sound of a recording.
pub(crate) fn start_output(
    engine: &Engine,
    name: &'static str,
    settings: &RecordingSettings,
    encoders: &[EncoderReport],
    sink: impl PacketSink + 'static,
) -> Result<(Output, RecordingVideo)> {
    let (container, audio) = (settings.container, settings.audio_codec);
    if !container_supports(container.muxer(), audio.encoder()) {
        return Err(Error::unsupported(format!(
            "The installed FFmpeg version cannot write {} audio to {} files.",
            audio.label(),
            container.extension().to_uppercase()
        )));
    }
    let request = OutputRequest {
        name,
        size: settings.size,
        audio: Some(AudioSpec {
            codec: audio,
            kbps: settings.audio_kbps,
            tracks: settings.track_indices().collect(),
        }),
        sink: Box::new(sink),
        on_end: Box::new(|_| {}),
    };
    let output = engine.start_output(request, |format| {
        candidates(encoders, &settings.video, format, Purpose::Recording)
    })?;
    let encoder = output.status().encoder;
    let video = RecordingVideo {
        codec: settings.video.codec.label().into(),
        encoder: find_encoder(&encoder).map_or(encoder, |e| e.name.into()),
        size: output.format.size,
        fps: output.format.fps.as_f64(),
    };
    Ok((output, video))
}

impl Recorder {
    /// `on_event` is called from different threads.
    pub fn new(
        engine: Arc<Engine>,
        on_event: impl Fn(RecordingEvent) + Send + Sync + 'static,
    ) -> Self {
        Self {
            engine,
            runner: Runner::new("recording"),
            on_event: Arc::new(on_event),
        }
    }

    /// Opens encoders and the file, which can take a moment.
    pub fn start(&self, request: &RecordingRequest) -> Result<RecordingEntry> {
        let on_event = self.on_event.clone();
        let running = self.runner.start(
            || self.open(request),
            |running| (self.on_event)(RecordingEvent::Started(running.data.entry.clone())),
            move |active, status, outcome| on_event(ended(&active.entry, status, outcome)),
        )?;
        Ok(running.data.entry.clone())
    }

    fn open(&self, request: &RecordingRequest) -> Result<(Output, Active)> {
        let settings = &request.settings;
        settings.validate()?;
        let format = self.engine.output_format(settings.size);
        let started_at = local_time();
        let path = new_file(request, started_at, format, settings.container, "")?;
        let sink = FileSink::new(FileSinkConfig {
            path: path.clone(),
            container: settings.container,
            limits: request.limits,
        });
        let file = sink.state();
        let (output, video) =
            start_output(&self.engine, "recording", settings, &request.encoders, sink)?;
        let entry = RecordingEntry {
            id: RecordingId::new(),
            path: path.display().to_string(),
            started_at,
            duration_ms: 0,
            size_bytes: 0,
            video,
            state: RecordingState::Recording,
            note: None,
        };
        tracing::info!(encoder = entry.video.encoder, size = %format.size, "recording started");
        Ok((output, Active { file, entry }))
    }

    pub fn set_paused(&self, paused: bool) -> Result<()> {
        let running = self.runner.active()?;
        if running.is_finishing() {
            return Err(Error::state("The recording is already ending."));
        }
        running.output.set_paused(paused);
        Ok(())
    }

    /// Ends the recording. The file is complete when the `Ended` event arrives.
    pub fn stop(&self) -> Result<()> {
        self.runner.stop()
    }

    pub fn is_idle(&self) -> bool {
        self.runner.is_idle()
    }

    /// Ends a running recording and waits until its file is complete.
    pub fn finish(&self, timeout: Duration) -> bool {
        self.runner.finish(timeout)
    }

    pub fn status(&self) -> RecorderStatus {
        self.runner.with(|slot| match slot {
            Slot::Idle => RecorderStatus {
                phase: RecorderPhase::Idle,
                recording: None,
            },
            Slot::Starting => RecorderStatus {
                phase: RecorderPhase::Starting,
                recording: None,
            },
            Slot::Active(running) => {
                let output = running.output.status();
                let phase = if running.is_finishing() {
                    RecorderPhase::Finishing
                } else if output.paused {
                    RecorderPhase::Paused
                } else {
                    RecorderPhase::Recording
                };
                let Active { file, entry } = &*running.data;
                let recording = RecordingStatus {
                    id: entry.id.clone(),
                    path: entry.path.clone(),
                    output,
                    free_bytes: file.free_bytes.load(Ordering::Relaxed),
                    low_space: file.low_space.load(Ordering::Relaxed),
                };
                RecorderStatus {
                    phase,
                    recording: Some(recording),
                }
            }
        })
    }
}

fn ended(entry: &RecordingEntry, status: &SessionStatus, outcome: Outcome) -> RecordingEvent {
    tracing::info!(
        duration_ms = status.duration_ms,
        frames = status.frames,
        dropped = status.dropped,
        "recording ended"
    );
    let mut entry = entry.clone();
    entry.duration_ms = status.duration_ms;
    entry.size_bytes = std::fs::metadata(&entry.path).map_or(0, |m| m.len());
    let error = match outcome {
        Outcome::Complete => {
            entry.state = RecordingState::Complete;
            None
        }
        Outcome::Failed(e) => {
            tracing::error!(error = %e.log_line(), "recording failed");
            entry.state = RecordingState::Failed;
            entry.note = Some(e.message.clone());
            Some(e)
        }
    };
    RecordingEvent::Ended { entry, error }
}

/// Saves a picture as PNG and returns its path.
pub fn save_screenshot(shot: &Screenshot, folder: &Path, name: &str) -> Result<PathBuf> {
    let pixels: Vec<u8> = shot
        .pixels
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            &pixels,
            shot.size.width,
            shot.size.height,
            ExtendedColorType::Rgb8,
        )
        .map_err(|e| {
            Error::internal("The screenshot could not be encoded.").with_detail(e.to_string())
        })?;
    std::fs::create_dir_all(folder)
        .context("The recording folder could not be created. Check the path in Settings.")?;
    let path = unique_path(folder, name, "png");
    std::fs::File::create_new(&path)
        .and_then(|mut file| file.write_all(&png))
        .context("The screenshot could not be saved.")?;
    Ok(path)
}

/// File name for a screenshot taken now.
pub fn screenshot_name() -> String {
    let time = local_time();
    format!(
        "Screenshot {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        time.year(),
        time.month() as u8,
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}
