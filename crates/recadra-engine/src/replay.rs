//! Keeps the last seconds of the program output, so that something can still be saved after
//! it has happened.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use recadra_core::{Error, RecordingId, Result};
use recadra_encoding::{
    FileSinkConfig, Outcome, OutputFormat, ReplayBuffer, ReplayLimits, SessionStatus,
};
use recadra_project::{Container, RecordingEntry, RecordingState, RecordingVideo};
use serde::Serialize;
use ts_rs::TS;

use crate::engine::Engine;
use crate::recorder::{RecordingRequest, local_time, new_file, start_output};
use crate::runner::{Runner, Slot};

/// Memory for the encoded picture and sound. That is enough for 30 seconds of noise in full HD
/// at 60 FPS, which needs far more than any other picture.
const MEMORY: usize = 1 << 30;

/// Replays begin with a keyframe. With fewer of them, they would be much too long.
const KEYFRAME_INTERVAL_S: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ReplayPhase {
    Off,
    /// Encoders are being opened.
    Starting,
    On,
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReplayStatus {
    pub phase: ReplayPhase,
    /// Length of the video that could be saved right now.
    pub length_ms: u64,
    /// Memory that is needed for it.
    pub memory_bytes: u64,
    /// A replay is being written to the disk.
    pub saving: bool,
    pub output: Option<SessionStatus>,
}

struct Active {
    buffer: Arc<ReplayBuffer>,
    format: OutputFormat,
    container: Container,
    video: RecordingVideo,
}

/// Uses an encoder of its own, so that a recording can start, pause and end independently.
pub struct Replay {
    engine: Arc<Engine>,
    runner: Arc<Runner<Active>>,
    /// Held while a file is written.
    saving: Mutex<()>,
    on_end: Arc<dyn Fn(Option<Error>) + Send + Sync>,
}

const fn length(seconds: u32) -> Duration {
    Duration::from_secs(seconds as u64)
}

impl Replay {
    /// `on_end` is called on another thread, with an error if the replay did not end because
    /// of the user.
    pub fn new(
        engine: Arc<Engine>,
        on_end: impl Fn(Option<Error>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            engine,
            runner: Runner::new("replay"),
            saving: Mutex::new(()),
            on_end: Arc::new(on_end),
        }
    }

    /// Opens encoders, which can take a moment. Picture and sound are the same as in a
    /// recording.
    pub fn start(&self, request: &RecordingRequest) -> Result<()> {
        let on_end = self.on_end.clone();
        self.runner.start(
            || {
                let mut settings = request.settings.clone();
                settings.validate()?;
                let interval = &mut settings.video.keyframe_interval_s;
                *interval = (*interval).min(KEYFRAME_INTERVAL_S);
                let buffer = ReplayBuffer::new(ReplayLimits {
                    length: length(settings.replay_seconds),
                    bytes: MEMORY,
                });
                let (output, video) = start_output(
                    &self.engine,
                    "replay",
                    &settings,
                    &request.encoders,
                    buffer.sink(),
                )?;
                tracing::info!(encoder = video.encoder, size = %video.size, "replay started");
                let active = Active {
                    buffer,
                    format: output.format,
                    container: settings.container,
                    video,
                };
                Ok((output, active))
            },
            |_| {},
            move |_, status, outcome| {
                tracing::info!(
                    duration_ms = status.duration_ms,
                    frames = status.frames,
                    dropped = status.dropped,
                    "replay ended"
                );
                on_end(match outcome {
                    Outcome::Complete => None,
                    Outcome::Failed(e) => Some(e),
                });
            },
        )?;
        Ok(())
    }

    /// Forgets everything that was not saved.
    pub fn stop(&self) -> Result<()> {
        self.runner.stop()
    }

    /// Applies at once, but what has already been forgotten does not come back.
    pub fn set_length(&self, seconds: u32) {
        self.runner.with(|slot| {
            if let Slot::Active(running) = slot {
                running.data.buffer.set_length(length(seconds));
            }
        });
    }

    /// Writes the last seconds into a new file. The request only decides about its name and
    /// folder. Meanwhile, the replay goes on.
    ///
    /// Waits while another file is being written, because that one ends too early. `saved` runs
    /// before [`Replay::finish`] can return.
    pub fn save(
        &self,
        request: &RecordingRequest,
        saved: impl FnOnce(RecordingEntry),
    ) -> Result<()> {
        let _saving = self.saving.lock();
        if self.is_off() {
            return Err(Error::state(
                "The replay is off, so there is nothing to save. Switch it on first.",
            ));
        }
        let active = self.runner.active()?.data.clone();
        let (time, start) = (local_time(), Instant::now());
        let path = new_file(request, time, active.format, active.container, "Replay ")?;
        let length = active.buffer.save(FileSinkConfig {
            path: path.clone(),
            container: active.container,
            limits: request.limits,
        })?;
        let entry = RecordingEntry {
            id: RecordingId::new(),
            path: path.display().to_string(),
            started_at: time - length,
            duration_ms: length.as_millis() as u64,
            size_bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
            video: active.video.clone(),
            state: RecordingState::Complete,
            note: Some("Saved from the replay".into()),
        };
        tracing::info!(
            duration_ms = entry.duration_ms,
            bytes = entry.size_bytes,
            ms = start.elapsed().as_millis() as u64,
            "replay saved"
        );
        saved(entry);
        Ok(())
    }

    pub fn is_off(&self) -> bool {
        self.runner.is_idle()
    }

    /// Switches the replay off and waits until a file that is being written is complete.
    pub fn finish(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        let ended = self.runner.finish(timeout);
        let left = timeout.saturating_sub(start.elapsed());
        self.saving.try_lock_for(left).is_some() && ended
    }

    pub fn status(&self) -> ReplayStatus {
        let saving = self.saving.is_locked();
        let without_output = |phase| ReplayStatus {
            phase,
            length_ms: 0,
            memory_bytes: 0,
            saving,
            output: None,
        };
        self.runner.with(|slot| match slot {
            Slot::Idle => without_output(ReplayPhase::Off),
            Slot::Starting => without_output(ReplayPhase::Starting),
            Slot::Active(running) => {
                let content = running.data.buffer.content();
                ReplayStatus {
                    phase: if running.is_finishing() {
                        ReplayPhase::Stopping
                    } else {
                        ReplayPhase::On
                    },
                    length_ms: content.length.as_millis() as u64,
                    memory_bytes: content.bytes as u64,
                    saving,
                    output: Some(running.output.status()),
                }
            }
        })
    }
}
