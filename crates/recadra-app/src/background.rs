//! Work that happens without the user: saving, measuring and reacting to devices.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use recadra_core::Result;
use recadra_diagnostics::{SystemMonitor, free_disk_space};
use recadra_encoding::{ENCODERS, EncoderReport, detect, sort_by_preference};
use recadra_engine::recorder::recordings_folder;
use recadra_ffmpeg::quick_sync;
use recadra_hotkeys::KeyCombo;

use crate::event::{Change, EncoderOverview};
use crate::outputs::uses_quick_sync;
use crate::shell;
use crate::studio::{Activity, Studio};

pub(crate) enum Task {
    /// A system-wide hotkey was pressed.
    Pressed(KeyCombo),
    DevicesChanged,
    Quit,
}

const TICK: Duration = Duration::from_millis(250);

/// Changes are saved when nothing else happened for this long, but not much later than
/// the second time after the first change.
const SAVE_AFTER: (Duration, Duration) = (Duration::from_millis(800), Duration::from_secs(5));

/// Time until saving is tried again after it failed.
const SAVE_RETRY: Duration = Duration::from_secs(15);

const FINISH_RECORDING: Duration = Duration::from_secs(60);
const FINISH_STREAM: Duration = Duration::from_secs(8);
/// Cancelled work removes its incomplete file.
const FINISH_JOBS: Duration = Duration::from_secs(5);

impl Studio {
    pub(crate) fn start_background(self: &Arc<Self>, tasks: Receiver<Task>) -> Result<()> {
        let studio = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("app tasks".into())
            .spawn(move || {
                for task in tasks {
                    let Some(studio) = studio.upgrade() else {
                        return;
                    };
                    match task {
                        Task::Pressed(combo) => studio.pressed(&combo),
                        Task::DevicesChanged => studio.events.send(Change::Devices),
                        Task::Quit => return,
                    }
                }
            })?;
        let studio = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("app watch".into())
            .spawn(move || watch(&studio))?;
        Ok(())
    }

    /// Finds out which encoders work. Results are remembered until the graphics driver
    /// or FFmpeg changes.
    pub(crate) fn test_encoders(&self, again: bool) {
        let Some(ffmpeg) = &self.info.ffmpeg else {
            return;
        };
        {
            let mut state = self.state.lock();
            if state.encoders.testing {
                return;
            }
            state.encoders = EncoderOverview {
                testing: true,
                reports: Vec::new(),
            };
            self.events.send(Change::Encoders(state.encoders.clone()));
        }
        let cache = self.store.paths().encoder_cache_file();
        if again {
            let _ = std::fs::remove_file(&cache);
        }
        let adapters = recadra_video::list_adapters().unwrap_or_default();
        let adapters: Vec<_> = adapters
            .iter()
            .map(|a| format!("{} {}", a.name, a.driver))
            .collect();
        let key = format!(
            "1|{}|{}|{}",
            ffmpeg.version,
            ffmpeg.configuration,
            adapters.join("|")
        );
        let (me, probe) = (self.me.clone(), self.probe.clone());
        let publish = move |mut reports: Vec<EncoderReport>, testing: bool| {
            let Some(studio) = me.upgrade() else { return };
            sort_by_preference(&mut reports, studio.engine.status().graphics.encoders);
            let mut state = studio.state.lock();
            state.encoders = EncoderOverview { testing, reports };
            studio.events.send(Change::Encoders(state.encoders.clone()));
        };
        let work = move || {
            let mut so_far = Vec::new();
            let reports = detect(Some(&cache), &key, |info| {
                let result = probe(info);
                so_far.push(EncoderReport::new(info, result.clone()));
                if so_far.len() < ENCODERS.len() {
                    publish(so_far.clone(), true);
                }
                result
            });
            publish(reports, false);
        };
        if let Err(e) = std::thread::Builder::new()
            .name("encoder test".into())
            .spawn(work)
        {
            self.state.lock().encoders.testing = false;
            self.events.error(&e.into());
        }
    }

    /// Writes all changed files.
    pub(crate) fn save(&self) {
        let _order = self.saving.lock();
        let (unsaved, settings, profile, collection, library) = {
            let mut state = self.state.lock();
            let unsaved = std::mem::take(&mut state.unsaved);
            (
                unsaved,
                unsaved.settings.then(|| state.settings.clone()),
                unsaved.profile.then(|| state.profile.clone()),
                unsaved.collection.then(|| state.collection.clone()),
                unsaved.library.then(|| state.library.clone()),
            )
        };
        let results = [
            settings.map(|s| self.store.save_settings(&s)),
            profile.map(|p| self.store.save_profile(&p)),
            collection.map(|c| self.store.save_collection(&c)),
            library.map(|l| self.store.save_library(&l)),
        ];
        let failed = results.into_iter().flatten().find_map(Result::err);
        match failed {
            None => self.save_failed.store(false, Ordering::Release),
            Some(e) => {
                // Everything is written again, because it does not hurt.
                self.state.lock().touch(|u| {
                    u.settings |= unsaved.settings;
                    u.profile |= unsaved.profile;
                    u.collection |= unsaved.collection;
                    u.library |= unsaved.library;
                });
                if !self.save_failed.swap(true, Ordering::AcqRel) {
                    self.events.error(&recadra_core::Error {
                        message: format!("Your changes could not be saved. {}", e.message),
                        ..e
                    });
                }
            }
        }
    }

    fn should_save(&self) -> bool {
        let Some((first, last)) = self.state.lock().unsaved.since else {
            return false;
        };
        if self.save_failed.load(Ordering::Acquire) {
            return last.elapsed() > SAVE_RETRY;
        }
        last.elapsed() > SAVE_AFTER.0 || first.elapsed() > SAVE_AFTER.1
    }

    /// A recording, stream or conversion is running.
    pub(crate) fn is_working(&self) -> bool {
        !self.recorder.is_idle() || !self.streamer.is_idle() || !self.jobs.lock().is_empty()
    }

    fn activity(&self) -> Activity {
        Activity {
            recording: !self.recorder.is_idle(),
            streaming: !self.streamer.is_idle(),
            replay: !self.replay.is_off(),
        }
    }

    pub(crate) fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    /// Completes recordings, ends the stream and saves everything.
    pub fn shutdown(&self) {
        if self.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        tracing::info!("closing");
        // No key may start anything any more.
        drop(self.hotkeys.lock().take());
        for job in &*self.jobs.lock() {
            job.cancel();
        }
        let _ = self.recorder.stop();
        let _ = self.streamer.stop();
        let _ = self.replay.stop();
        if !self.streamer.finish(FINISH_STREAM) {
            tracing::warn!("the stream did not end in time");
        }
        if !self.recorder.finish(FINISH_RECORDING) {
            tracing::error!("the recording could not be completed in time");
        }
        if !self.replay.finish(FINISH_RECORDING) {
            tracing::error!("the replay could not be saved in time");
        }
        let start = Instant::now();
        while !self.jobs.lock().is_empty() && start.elapsed() < FINISH_JOBS {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.save();
        // Drivers can hang if they are in use when the process ends.
        quick_sync::release();
        let _ = self.tasks.send(Task::Quit);
    }
}

/// Prepares the encoder of the next recording or stream, so that it starts at once. This
/// takes about a second and happens on a thread of its own.
fn prepare_quick_sync(studio: Arc<Studio>) {
    let prepare = move || {
        if let Err(e) = quick_sync::prepare(|| !studio.is_stopping()) {
            tracing::warn!(error = %e.log_line(), "Quick Sync is not prepared");
        }
    };
    // Without it, the encoder only takes longer to open.
    let _ = std::thread::Builder::new()
        .name("quick sync".into())
        .spawn(prepare);
}

fn watch(studio: &Weak<Studio>) {
    let mut monitor = SystemMonitor::new();
    let mut measured = Instant::now();
    let mut hidden = false;
    let mut plugins = Vec::new();
    let mut activity = Activity::default();
    let mut prepared = false;
    loop {
        std::thread::sleep(TICK);
        let Some(studio) = studio.upgrade() else {
            return;
        };
        if studio.is_stopping() {
            return;
        }
        let graphics = studio.engine.status().graphics;
        let (window, uses_quick_sync) = {
            let mut state = studio.state.lock();
            // The graphics card can change at any time.
            if sort_by_preference(&mut state.encoders.reports, graphics.encoders) {
                studio.events.send(Change::Encoders(state.encoders.clone()));
            }
            // The own window must not appear in captures of the display, but stays visible
            // for other programs when nothing captures it.
            let hide = graphics.captures_display && state.settings.hide_from_capture;
            let window = state.window.map(|w| (w, hide));
            (window, uses_quick_sync(&state.encoders, &state.profile))
        };
        if let Some((window, hide)) = window
            && hide != hidden
        {
            shell::hide_from_capture(window, hide);
            hidden = hide;
        }
        let current = studio.activity();
        // Every output needs a new connection. Nothing may disturb a recording or a stream. A
        // replay takes one as well, so the next recording gets another one at once.
        let prepare = uses_quick_sync && !current.recording && !current.streaming;
        if prepare && (!prepared || current.replay != activity.replay) {
            prepare_quick_sync(studio.clone());
        }
        prepared = prepare;
        if current != activity {
            activity = current;
            // Applies to this thread, which runs until the end of the program. A replay does
            // not need the computer when nobody uses it.
            shell::keep_awake(activity.recording || activity.streaming);
            studio.host.activity(activity);
        }
        if studio.should_save() {
            studio.save();
        }
        if measured.elapsed() >= Duration::from_secs(1) {
            measured = Instant::now();
            let load = monitor.sample();
            let settings = studio.state.lock().profile.recording.clone();
            let free = recordings_folder(&settings)
                .and_then(|f| free_disk_space(&f))
                .ok();
            let mut state = studio.state.lock();
            (state.load, state.free_bytes) = (Some(load), free);
            drop(state);
            // Plugins can fail at any time.
            let list = studio.plugins.list();
            if list != plugins {
                plugins.clone_from(&list);
                studio.events.send(Change::Plugins(list));
            }
        }
    }
}
