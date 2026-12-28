//! Recording, replays, streaming and the list of recordings.

use std::path::{Path, PathBuf};

use recadra_core::{Error, ProfileId, RecordingId, Result};
use recadra_encoding::detect::{choose, detect};
use recadra_encoding::{
    ClipSettings, DiskLimits, EncoderFamily, EncoderReport, EncoderState, Job, JobState,
    create_clip, remux_recording, repair_recording, sort_by_preference,
};
use recadra_engine::recorder::{recordings_folder, save_screenshot, screenshot_name};
use recadra_engine::{RecordingEvent, RecordingRequest};
use recadra_project::profile::VideoCodec;
use recadra_project::{
    AppSettings, Container, Profile, RecordingEntry, RecordingState, StreamServer,
};
use recadra_streaming::{StreamEvent, StreamKey, StreamRequest, StreamService, key_name};

use crate::clips;
use crate::event::*;
use crate::shell;
use crate::signal::Signal;
use crate::studio::Studio;

/// What a new file is made for.
enum Task {
    Convert,
    Repair,
    Clip(ClipSettings),
}

impl Task {
    fn kind(&self) -> JobKind {
        match self {
            Self::Convert => JobKind::Convert,
            Self::Repair => JobKind::Repair,
            Self::Clip(_) => JobKind::Clip,
        }
    }
}

pub(crate) struct RunningJob {
    id: u32,
    task: Task,
    recording: RecordingId,
    job: Job,
}

impl RunningJob {
    pub fn info(&self) -> JobInfo {
        JobInfo {
            id: self.id,
            kind: self.task.kind(),
            recording: self.recording.clone(),
            state: self.job.state(),
        }
    }

    pub fn cancel(&self) {
        self.job.cancel();
    }
}

/// Encoders to choose from, those of the given graphics card first. While they are still
/// being tested, all of them are tried.
fn encoders(
    overview: &EncoderOverview,
    codec: VideoCodec,
    card: Option<EncoderFamily>,
) -> Vec<EncoderReport> {
    let works = |r: &EncoderReport| r.codec == codec && r.is_available();
    let mut reports = if overview.testing && !overview.reports.iter().any(works) {
        detect(None, "", |_| EncoderState::Available { fps: 0 })
    } else {
        overview.reports.clone()
    };
    sort_by_preference(&mut reports, card);
    reports
}

/// Whether the next recording or stream will use Quick Sync, as far as that is known.
pub(crate) fn uses_quick_sync(overview: &EncoderOverview, profile: &Profile) -> bool {
    let outputs = [&profile.recording.video, &profile.streaming.video];
    !overview.testing
        && outputs.into_iter().any(|video| {
            choose(&overview.reports, video.codec, video.encoder.as_deref())
                .is_ok_and(|list| list.first().is_some_and(|e| e.family == EncoderFamily::Qsv))
        })
}

impl Studio {
    /// Plays a sound if the user wants to hear it.
    fn signal(&self, signal: Signal, wanted: fn(&AppSettings) -> bool) {
        if !self.is_stopping() && wanted(&self.state.lock().settings) {
            self.host.signal(signal);
        }
    }

    // Recording

    /// The current settings and names for a recording that begins now.
    fn recording_request(&self) -> Result<RecordingRequest> {
        recadra_ffmpeg::require()?;
        let card = self.engine.status().graphics.encoders;
        let state = self.state.lock();
        let settings = state.profile.recording.clone();
        Ok(RecordingRequest {
            scene: state.collection.current()?.name.clone(),
            profile: state.profile.name.clone(),
            limits: DiskLimits {
                warn_mb: state.settings.disk_warning_mb.into(),
                stop_mb: state.settings.disk_stop_mb.into(),
            },
            encoders: encoders(&state.encoders, settings.video.codec, card),
            settings,
        })
    }

    pub fn start_recording(&self) -> Result<()> {
        let started = self
            .recording_request()
            .and_then(|request| self.recorder.start(&request));
        if started.is_err() {
            self.signal(Signal::Failed, |s| s.output_sounds);
        }
        started.map(|_| ())
    }

    pub fn pause_recording(&self, paused: bool) -> Result<()> {
        self.recorder.set_paused(paused)
    }

    pub fn stop_recording(&self) -> Result<()> {
        self.recorder.stop()
    }

    pub(crate) fn on_recording(&self, event: RecordingEvent) {
        match event {
            RecordingEvent::Started(entry) => {
                self.change_library(|library| {
                    library.add(entry);
                    Ok(())
                });
                self.signal(Signal::On, |s| s.output_sounds);
            }
            RecordingEvent::Ended { entry, error } => {
                self.change_library(|library| {
                    *library.get_mut(&entry.id)? = entry.clone();
                    Ok(())
                });
                let signal = if error.is_none() {
                    Signal::Off
                } else {
                    Signal::Failed
                };
                self.signal(signal, |s| s.output_sounds);
                if let Some(e) = error {
                    tracing::error!(error = %e.log_line(), "recording ended");
                    self.events.notice(Notice {
                        level: NoticeLevel::Error,
                        message: format!("The recording has ended. {}", e.message),
                        detail: e.detail.as_deref().map(recadra_diagnostics::redact),
                        action: Some(NoticeAction::RevealRecording {
                            recording: entry.id,
                        }),
                    });
                    return;
                }
                self.announce(entry, |name| format!("Recording saved as {name}."));
            }
        }
    }

    /// Tells the user about a complete file, or creates the copy that they want of it.
    fn announce(&self, entry: RecordingEntry, message: fn(&str) -> String) {
        let copy = {
            let settings = &self.state.lock().profile.recording;
            settings.remux_to_mp4 && entry.path.to_lowercase().ends_with(".mkv")
        };
        if copy && !self.is_stopping() {
            if let Err(e) = self.start_job(&entry.id, Task::Convert) {
                self.events.error(&e);
            }
            return;
        }
        let name = shell::file_name(Path::new(&entry.path));
        self.events.notice(Notice {
            level: NoticeLevel::Success,
            message: message(&name),
            detail: None,
            action: Some(NoticeAction::RevealRecording {
                recording: entry.id,
            }),
        });
    }

    // Replay

    /// From now on, the last seconds are kept in memory. Only the user can start this.
    pub fn start_replay(&self) -> Result<()> {
        let started = self
            .recording_request()
            .and_then(|request| self.replay.start(&request));
        let signal = if started.is_ok() {
            Signal::On
        } else {
            Signal::Failed
        };
        self.signal(signal, |s| s.replay_sounds);
        started
    }

    pub fn stop_replay(&self) -> Result<()> {
        self.replay.stop()
    }

    pub(crate) fn on_replay_end(&self, error: Option<Error>) {
        let Some(e) = error else {
            self.signal(Signal::Off, |s| s.replay_sounds);
            return;
        };
        self.signal(Signal::Failed, |s| s.replay_sounds);
        self.events.error(&Error {
            message: format!("The replay was switched off. {}", e.message),
            ..e
        });
    }

    /// Saves the last seconds next to the recordings.
    pub fn save_replay(&self) -> Result<()> {
        let saved = |entry: RecordingEntry| {
            self.signal(Signal::Saved, |s| s.replay_sounds);
            self.change_library(|library| {
                library.add(entry.clone());
                Ok(())
            });
            self.announce(entry, |name| format!("Replay saved as {name}."));
        };
        self.recording_request()
            .and_then(|request| self.replay.save(&request, saved))
            .inspect_err(|_| self.signal(Signal::Failed, |s| s.replay_sounds))
    }

    /// Changes the list of recordings and saves it at once, so that it is correct even
    /// after a crash.
    fn change_library(&self, change: impl FnOnce(&mut recadra_project::Library) -> Result<()>) {
        {
            let mut state = self.state.lock();
            if change(&mut state.library).is_err() {
                // The entry was removed from the list in the meantime.
                return;
            }
            state.touch(|u| u.library = true);
            self.events.send(Change::Library(state.library.clone()));
        }
        self.save();
    }

    /// Saves the current picture next to the recordings.
    pub fn take_screenshot(&self) -> Result<()> {
        let shot = self.engine.screenshot()?;
        let folder = recordings_folder(&self.state.lock().profile.recording)?;
        let path = save_screenshot(&shot, &folder, &screenshot_name())?;
        let message = format!("Screenshot saved as {}.", shell::file_name(&path));
        let action = Some(NoticeAction::RevealFile {
            file: self.remember_file(path),
        });
        self.events.notice(Notice {
            level: NoticeLevel::Success,
            message,
            detail: None,
            action,
        });
        Ok(())
    }

    /// Only files that Recadra has created can be shown later.
    pub(crate) fn remember_file(&self, path: PathBuf) -> u32 {
        let files = &mut self.state.lock().files;
        files.push(path);
        files.len() as u32 - 1
    }

    pub fn reveal_file(&self, file: u32) -> Result<()> {
        let path = self.state.lock().files.get(file as usize).cloned();
        shell::reveal(&path.ok_or_else(|| Error::not_found("The file is not known any more."))?)
    }

    // Library

    fn recording(&self, id: &RecordingId) -> Result<RecordingEntry> {
        self.state.lock().library.get(id).cloned()
    }

    /// Opens a recording with the default player.
    pub fn open_recording(&self, recording: RecordingId) -> Result<()> {
        shell::open(Path::new(&self.recording(&recording)?.path))
    }

    /// Shows a recording in Explorer.
    pub fn reveal_recording(&self, recording: RecordingId) -> Result<()> {
        shell::reveal(Path::new(&self.recording(&recording)?.path))
    }

    pub fn open_recordings_folder(&self) -> Result<()> {
        let folder = recordings_folder(&self.state.lock().profile.recording)?;
        shell::open_folder(&folder)
    }

    /// Removes an entry from the list. The file is not touched.
    pub fn forget_recording(&self, recording: RecordingId) -> Result<()> {
        let mut state = self.state.lock();
        let entry = state.library.get(&recording)?;
        if entry.state == RecordingState::Recording {
            return Err(Error::state("The recording is still running."));
        }
        state.library.forget(&recording)?;
        state.touch(|u| u.library = true);
        self.events.send(Change::Library(state.library.clone()));
        Ok(())
    }

    /// Entries whose file was moved or deleted.
    pub fn missing_recordings(&self) -> Result<Vec<RecordingId>> {
        let entries = self.state.lock().library.entries.clone();
        Ok(entries
            .into_iter()
            .filter(|e| !Path::new(&e.path).exists())
            .map(|e| e.id)
            .collect())
    }

    /// Copies a recording into an MP4 file without encoding it again.
    pub fn convert_recording(&self, recording: RecordingId) -> Result<()> {
        self.start_job(&recording, Task::Convert)
    }

    /// Creates a complete copy of a recording that was interrupted.
    pub fn repair_recording(&self, recording: RecordingId) -> Result<()> {
        self.start_job(&recording, Task::Repair)
    }

    /// Creates a new file with a part of a recording. The recording stays as it is.
    pub fn create_clip(&self, recording: RecordingId, clip: ClipSettings) -> Result<()> {
        self.start_job(&recording, Task::Clip(clip))
    }

    fn start_job(&self, id: &RecordingId, task: Task) -> Result<()> {
        recadra_ffmpeg::require()?;
        let entry = self.finished_recording(id)?;
        let path = Path::new(&entry.path);
        let encoders = {
            let card = self.engine.status().graphics.encoders;
            encoders(&self.state.lock().encoders, VideoCodec::H264, card)
        };
        // The end of the job waits for this lock, so it always finds its entry.
        let mut jobs = self.jobs.lock();
        // Several clips can be made at the same time.
        if task.kind() != JobKind::Clip
            && jobs
                .iter()
                .any(|j| j.recording == *id && j.task.kind() == task.kind())
        {
            return Err(Error::state("This recording is already being processed."));
        }
        let number = jobs.iter().map(|j| j.id).max().unwrap_or(0) + 1;
        let me = self.me.clone();
        let on_end = move |state: &JobState| {
            if let Some(studio) = me.upgrade() {
                studio.on_job(number, state);
            }
        };
        let job = match &task {
            Task::Convert => remux_recording(path, Container::Mp4, on_end)?,
            Task::Repair => repair_recording(path, on_end)?,
            Task::Clip(clip) => create_clip(path, clip, &encoders, on_end)?,
        };
        jobs.push(RunningJob {
            id: number,
            task,
            recording: id.clone(),
            job,
        });
        Ok(())
    }

    pub fn cancel_job(&self, job: u32) -> Result<()> {
        if let Some(job) = self.jobs.lock().iter().find(|j| j.id == job) {
            job.cancel();
        }
        Ok(())
    }

    fn on_job(&self, number: u32, end: &JobState) {
        let job = {
            let mut jobs = self.jobs.lock();
            let Some(index) = jobs.iter().position(|j| j.id == number) else {
                return;
            };
            jobs.remove(index)
        };
        match end {
            JobState::Done { path } => {
                let mut id = RecordingId::new();
                self.change_library(|library| {
                    let original = library.get(&job.recording)?.clone();
                    let copy = |note: &str| RecordingEntry {
                        id: id.clone(),
                        path: path.clone(),
                        size_bytes: std::fs::metadata(path).map_or(0, |m| m.len()),
                        state: RecordingState::Complete,
                        note: Some(note.into()),
                        ..original.clone()
                    };
                    let entry = match &job.task {
                        Task::Convert => copy("Converted without encoding again"),
                        Task::Repair => copy("Repaired copy"),
                        Task::Clip(clip) => clips::entry(&original, clip, Path::new(path))?,
                    };
                    id = entry.id.clone();
                    library.add(entry);
                    Ok(())
                });
                let name = shell::file_name(Path::new(path));
                self.events.notice(Notice {
                    level: NoticeLevel::Success,
                    message: match job.task {
                        Task::Convert => format!("Converted to {name}."),
                        Task::Repair => format!("Repaired as {name}."),
                        Task::Clip(_) => format!("Clip saved as {name}."),
                    },
                    detail: None,
                    action: Some(NoticeAction::RevealRecording { recording: id }),
                });
            }
            JobState::Failed { reason } => self.events.notice(Notice {
                level: NoticeLevel::Error,
                message: match job.task {
                    Task::Convert => format!("The conversion failed. {reason}"),
                    Task::Repair => format!("The repair failed. {reason}"),
                    Task::Clip(_) => format!("The clip was not created. {reason}"),
                },
                detail: None,
                action: Some(NoticeAction::RevealRecording {
                    recording: job.recording,
                }),
            }),
            JobState::Cancelled | JobState::Running { .. } => {}
        }
    }

    // Streaming

    /// Connects to the servers. Returns when all have accepted the stream.
    pub fn start_streaming(&self) -> Result<()> {
        recadra_ffmpeg::require()?;
        let card = self.engine.status().graphics.encoders;
        let (profile, settings, encoders) = {
            let state = self.state.lock();
            let settings = state.profile.streaming.clone();
            (
                state.profile.id.clone(),
                settings.clone(),
                encoders(&state.encoders, settings.video.codec, card),
            )
        };
        let keys = settings
            .servers()
            .into_iter()
            .map(|(server, address)| self.stream_key(&profile, server, address))
            .collect::<Result<_>>()?;
        self.streamer.start(&StreamRequest {
            settings,
            keys,
            encoders,
        })
    }

    /// Reads the key for a server and says what is missing.
    fn stream_key(
        &self,
        profile: &ProfileId,
        server: StreamServer,
        address: &str,
    ) -> Result<StreamKey> {
        if address.is_empty() {
            return Err(Error::invalid(match server {
                StreamServer::First => "Enter the server in Settings > Streaming first.",
                StreamServer::Second => {
                    "Enter the address of the second server in Settings > Streaming, or switch it \
                     off there."
                }
            }));
        }
        match self.secrets.read(&key_name(profile.as_str(), server))? {
            Some(key) => StreamKey::new(&key),
            None => Err(Error::invalid(match server {
                StreamServer::First => "Enter the stream key in Settings > Streaming first.",
                StreamServer::Second => {
                    "Enter the stream key of the second server in Settings > Streaming, or switch \
                     it off there."
                }
            })),
        }
    }

    /// Ends the stream, or stops connecting.
    pub fn stop_streaming(&self) -> Result<()> {
        self.streamer.stop()
    }

    /// Connects again without waiting for the next attempt.
    pub fn retry_streaming(&self) -> Result<()> {
        self.streamer.retry_now()
    }

    pub(crate) fn on_streaming(&self, event: StreamEvent) {
        match event {
            StreamEvent::Started { .. } => self.signal(Signal::On, |s| s.output_sounds),
            StreamEvent::ServerLost { server, error } => {
                self.signal(Signal::Failed, |s| s.output_sounds);
                self.events.error(&Error {
                    message: format!(
                        "{server} no longer gets the stream, but the other server does. {}",
                        error.message
                    ),
                    ..error
                });
            }
            StreamEvent::Ended { error, .. } => {
                let signal = if error.is_none() {
                    Signal::Off
                } else {
                    Signal::Failed
                };
                self.signal(signal, |s| s.output_sounds);
                if let Some(e) = error {
                    self.events.error(&Error {
                        message: format!("The stream has ended. {}", e.message),
                        ..e
                    });
                }
            }
        }
    }

    /// Stores a stream key of the current profile in Windows.
    pub fn set_stream_key(&self, server: StreamServer, key: String) -> Result<()> {
        let key = StreamKey::new(&key)?;
        let profile = self.state.lock().profile.id.clone();
        self.secrets
            .write(&key_name(profile.as_str(), server), key.reveal())?;
        self.key_changed(&profile, server, true);
        Ok(())
    }

    pub fn delete_stream_key(&self, server: StreamServer) -> Result<()> {
        let profile = self.state.lock().profile.id.clone();
        self.secrets.delete(&key_name(profile.as_str(), server))?;
        self.key_changed(&profile, server, false);
        Ok(())
    }

    /// Opens the page that shows the stream key. The interface only names the service.
    pub fn open_key_page(&self, service: StreamService) -> Result<()> {
        shell::open_page(service.key_page())
    }

    fn key_changed(&self, profile: &ProfileId, server: StreamServer, saved: bool) {
        let mut state = self.state.lock();
        // Another profile may have been opened while Windows stored the key.
        if state.profile.id == *profile {
            state.keys_saved.retain(|s| *s != server);
            if saved {
                state.keys_saved.push(server);
            }
            self.events.send(Change::Profile(state.profile_state()));
        }
    }

    /// Tests all encoders again, for example after a driver update.
    pub fn retest_encoders(&self) -> Result<()> {
        recadra_ffmpeg::require()?;
        if self.engine.is_busy() {
            return Err(Error::state(
                "Stop recording, streaming and the replay before testing the encoders.",
            ));
        }
        self.test_encoders(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use recadra_encoding::ENCODERS;

    use super::*;

    #[test]
    fn the_encoder_of_the_card_in_use_is_tried_first() {
        let card = Some(EncoderFamily::Qsv);
        let first = |overview: &EncoderOverview, card| {
            let list = encoders(overview, VideoCodec::H264, card);
            (list[0].id.clone(), list.len())
        };
        // At the start of the program nothing is known yet.
        let untested = EncoderOverview {
            testing: true,
            reports: Vec::new(),
        };
        let all = ENCODERS.len();
        assert_eq!(first(&untested, card), ("h264_qsv".into(), all));
        assert_eq!(first(&untested, None), ("h264_nvenc".into(), all));
        let tested = EncoderOverview {
            testing: false,
            reports: detect(None, "", |_| EncoderState::Available { fps: 300 }),
        };
        assert_eq!(first(&tested, card), ("h264_qsv".into(), all));
    }

    #[test]
    fn quick_sync_is_prepared_if_it_will_be_used() {
        let overview = |state: EncoderState, card| {
            let mut reports = detect(None, "", |_| state.clone());
            sort_by_preference(&mut reports, Some(card));
            EncoderOverview {
                testing: false,
                reports,
            }
        };
        let works = EncoderState::Available { fps: 300 };
        let intel = overview(works.clone(), EncoderFamily::Qsv);
        let nvidia = overview(works, EncoderFamily::Nvenc);
        let profile = Profile::new("Main");
        assert!(uses_quick_sync(&intel, &profile));
        assert!(!uses_quick_sync(&nvidia, &profile));

        let mut other = profile.clone();
        other.streaming.video.encoder = Some("h264_qsv".into());
        assert!(uses_quick_sync(&nvidia, &other));
        for video in [&mut other.recording.video, &mut other.streaming.video] {
            video.encoder = Some("h264_nvenc".into());
        }
        assert!(!uses_quick_sync(&intel, &other));

        // Something else would make the results of the test worse.
        let testing = EncoderOverview {
            testing: true,
            ..intel
        };
        assert!(!uses_quick_sync(&testing, &profile));
        let nothing = overview(EncoderState::NotIncluded, EncoderFamily::Qsv);
        assert!(!uses_quick_sync(&nothing, &profile));
    }
}
