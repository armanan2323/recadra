//! Work on finished recordings in the background.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use recadra_core::thread::work_in_background;
use recadra_core::{Context, Error, ErrorKind, Result};
use recadra_ffmpeg::{Interrupt, probe, remux, remux_part};
use recadra_project::filename::unique_path;
use recadra_project::profile::Container;
use serde::Serialize;
use ts_rs::TS;

use crate::clip::{self, ClipPicture, ClipSettings};
use crate::detect::EncoderReport;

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

    /// `work` creates the file `target`. It gets the function that reports its progress.
    fn spawn(
        target: PathBuf,
        work: impl FnOnce(&Path, Arc<Interrupt>, &mut dyn FnMut(Option<f32>)) -> Result<()>
        + Send
        + 'static,
        on_end: impl FnOnce(&JobState) + Send + 'static,
    ) -> Result<Self> {
        let job = Self {
            state: Arc::new(Mutex::new(JobState::Running { progress: None })),
            interrupt: Interrupt::new(),
        };
        let (state, interrupt) = (job.state.clone(), job.interrupt.clone());
        std::thread::Builder::new()
            .name("job".into())
            .spawn(move || {
                work_in_background();
                let result = work(&target, interrupt, &mut |progress| {
                    *state.lock() = JobState::Running { progress };
                });
                let end = match result {
                    Ok(()) => JobState::Done {
                        path: target.display().to_string(),
                    },
                    Err(e) if e.kind == ErrorKind::Cancelled => JobState::Cancelled,
                    Err(e) => {
                        tracing::warn!(error = %e.log_line(), "a new file was not completed");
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
    copy(source, target, container, on_end)
}

fn copy(
    source: &Path,
    target: PathBuf,
    container: Container,
    on_end: impl FnOnce(&JobState) + Send + 'static,
) -> Result<Job> {
    let source = source.to_owned();
    Job::spawn(
        target,
        move |target, interrupt, progress| {
            remux(&source, target, container.muxer(), interrupt, progress)
        },
        on_end,
    )
}

/// The kind of a file, by its name.
fn container_of(path: &Path) -> Option<Container> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    [Container::Mkv, Container::Mp4, Container::Mov]
        .into_iter()
        .find(|c| c.extension() == extension)
}

/// Creates a complete copy of a recording that was interrupted. The original stays
/// unchanged.
pub fn repair_recording(
    source: &Path,
    on_end: impl FnOnce(&JobState) + Send + 'static,
) -> Result<Job> {
    let container = container_of(source)
        .ok_or_else(|| Error::unsupported("Only MKV, MP4 and MOV files can be repaired."))?;
    probe(source).map_err(|e| Error {
        message: "The file contains no usable video. It ended before the first picture was \
                  written."
            .into(),
        ..e
    })?;
    let target = sibling(source, " (repaired)", container.extension())?;
    copy(source, target, container, on_end)
}

/// Creates an empty file next to `source`, so that nobody else takes its name.
fn reserve(source: &Path, suffix: &str, extension: &str) -> Result<PathBuf> {
    loop {
        let path = sibling(source, suffix, extension)?;
        match File::create_new(&path) {
            Ok(_) => return Ok(path),
            // Another clip was faster.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(e).context("No file can be created next to the recording.");
            }
        }
    }
}

/// Creates a new file with a part of a recording. The recording stays unchanged.
///
/// `encoders` are the ones to choose from. The best one that works is used.
pub fn create_clip(
    source: &Path,
    settings: &ClipSettings,
    encoders: &[EncoderReport],
    on_end: impl FnOnce(&JobState) + Send + 'static,
) -> Result<Job> {
    settings.validate()?;
    let copied = settings.picture == ClipPicture::Copy;
    let container = match container_of(source) {
        Some(container) if copied => container,
        None if copied => {
            return Err(Error::unsupported(
                "Only MKV, MP4 and MOV files can be copied.",
            ));
        }
        _ => Container::Mp4,
    };
    let target = reserve(source, settings.suffix(), container.extension())?;
    let (source, settings, encoders) = (source.to_owned(), settings.clone(), encoders.to_vec());
    let work =
        move |target: &Path, interrupt: Arc<Interrupt>, progress: &mut dyn FnMut(Option<f32>)| {
            let result = if copied {
                let part = settings.range_ns();
                remux_part(
                    &source,
                    target,
                    container.muxer(),
                    part,
                    interrupt,
                    progress,
                )
            } else {
                clip::render(&source, target, &settings, &encoders, interrupt, &mut |p| {
                    progress(Some(p))
                })
            };
            if result.is_err() {
                // This job has created the file, so nothing of the user is lost.
                let _ = std::fs::remove_file(target);
            }
            result
        };
    Job::spawn(target, work, on_end)
}
