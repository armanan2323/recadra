//! Work on finished recordings in the background.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use recadra_core::{Error, ErrorKind, Result};
use recadra_ffmpeg::{Interrupt, probe, remux};
use recadra_project::filename::unique_path;
use recadra_project::profile::Container;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum JobState {
    Running {
        /// 0 to 1, or nothing when the length is unknown.
        progress: Option<f32>,
    },
    Done {
        path: String,
    },
    Failed {
        reason: String,
    },
    Cancelled,
}

/// A task that runs on its own thread. Dropping the value does not stop it.
#[derive(Clone)]
pub struct Job {
    state: Arc<Mutex<JobState>>,
    interrupt: Arc<Interrupt>,
}

impl Job {
    pub fn state(&self) -> JobState {
        self.state.lock().clone()
    }

    pub fn cancel(&self) {
        self.interrupt.cancel();
    }

    fn spawn(
        source: PathBuf,
        target: PathBuf,
        container: Container,
        on_end: impl FnOnce(&JobState) + Send + 'static,
    ) -> Result<Self> {
        let job = Self {
            state: Arc::new(Mutex::new(JobState::Running { progress: None })),
            interrupt: Interrupt::new(),
        };
        let (state, interrupt) = (job.state.clone(), job.interrupt.clone());
        std::thread::Builder::new()
            .name("remux".into())
            .spawn(move || {
                let result = remux(&source, &target, container.muxer(), interrupt, |progress| {
                    *state.lock() = JobState::Running { progress };
                });
                let end = match result {
                    Ok(()) => JobState::Done {
                        path: target.display().to_string(),
                    },
                    Err(e) if e.kind == ErrorKind::Cancelled => JobState::Cancelled,
                    Err(e) => {
                        tracing::warn!(error = %e.log_line(), "remuxing failed");
                        JobState::Failed { reason: e.message }
                    }
                };
                *state.lock() = end.clone();
                on_end(&end);
            })?;
        Ok(job)
    }
}

/// Name for a new file next to `source`.
fn sibling(source: &Path, suffix: &str, extension: &str) -> Result<PathBuf> {
    let (Some(folder), Some(stem)) = (source.parent(), source.file_stem()) else {
        return Err(Error::invalid("This is not the path of a recording."));
    };
    Ok(unique_path(
        folder,
        &format!("{}{suffix}", stem.to_string_lossy()),
        extension,
    ))
}

/// Copies a recording into another container without encoding it again. The original
/// stays unchanged.
pub fn remux_recording(
    source: &Path,
    container: Container,
    on_end: impl FnOnce(&JobState) + Send + 'static,
) -> Result<Job> {
    let target = sibling(source, "", container.extension())?;
    Job::spawn(source.to_owned(), target, container, on_end)
}

/// Creates a complete copy of a recording that was interrupted. The original stays
/// unchanged.
pub fn repair_recording(
    source: &Path,
    on_end: impl FnOnce(&JobState) + Send + 'static,
) -> Result<Job> {
    let extension = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let container = match extension.as_str() {
        "mkv" => Container::Mkv,
        "mp4" => Container::Mp4,
        "mov" => Container::Mov,
        _ => {
            return Err(Error::unsupported(
                "Only MKV, MP4 and MOV files can be repaired.",
            ));
        }
    };
    probe(source).map_err(|e| Error {
        message: "The file contains no usable video. It ended before the first picture was \
                  written."
            .into(),
        ..e
    })?;
    let target = sibling(source, " (repaired)", container.extension())?;
    Job::spawn(source.to_owned(), target, container, on_end)
}
