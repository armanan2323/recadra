//! The running application.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use crossbeam_channel::{Sender, unbounded};
use parking_lot::Mutex;
use recadra_audio::{LevelReport, MonitorTarget};
use recadra_core::{
    APP_VERSION, Error, Language, Result, Rgba, SceneId, Size, SourceId, set_language,
};
use recadra_devices::{AudioDeviceWatcher, init_com};
use recadra_diagnostics::{LogBuffer, SystemLoad, crash_reports};
use recadra_encoding::{EncoderInfo, EncoderState};
use recadra_engine::{Engine, EngineOptions, MediaControl, Recorder, Replay};
use recadra_ffmpeg::SearchPaths;
use recadra_hotkeys::{GlobalHotkeys, HotkeyProblem};
use recadra_plugins::PluginHost;
use recadra_project::settings::{Theme, WindowPlacement};
use recadra_project::{AppPaths, AppSettings, Library, Profile, ProjectStore, StreamServer};
use recadra_scenes::source::ImageSettings;
use recadra_scenes::{MediaSettings, SceneCollection, SourceKind};
use recadra_streaming::{SecretStore, Streamer};

use crate::background::Task;
use crate::clips::Turns;
use crate::edit::{Edit, Edited};
use crate::event::*;
use crate::history::History;
use crate::outputs::RunningJob;
use crate::projects::saved_keys;
use crate::report::{IMAGES, MEDIA};
use crate::shell;
use crate::signal::Signal;

/// Kind of files that a dialog offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFilter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

/// What is running, for the title and the symbol in the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Activity {
    pub recording: bool,
    pub streaming: bool,
    /// The last seconds are kept in memory.
    pub replay: bool,
}

impl FileFilter {
    pub(crate) fn matches(&self, path: &Path) -> bool {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        extension.is_some_and(|e| self.extensions.contains(&e.as_str()))
    }
}

/// The window and dialogs around the application.
pub trait Host: Send + Sync {
    fn event(&self, event: AppEvent);
    fn activity(&self, activity: Activity);
    /// Plays a sound. Must not wait for its end.
    fn signal(&self, signal: Signal);
    fn open_file(&self, title: &str, filter: FileFilter) -> Option<PathBuf>;
    fn save_file(&self, title: &str, name: &str, filter: FileFilter) -> Option<PathBuf>;
    fn open_folder(&self, title: &str) -> Option<PathBuf>;
    /// Closes the window and ends the program.
    fn quit(&self);
}

/// Tests whether an encoder works.
pub type Probe = dyn Fn(&EncoderInfo) -> EncoderState + Send + Sync;

pub struct Options {
    pub paths: AppPaths,
    pub log: LogBuffer,
    pub host: Arc<dyn Host>,
    pub secrets: Box<dyn SecretStore>,
    pub probe: Arc<Probe>,
    /// Used unless the settings contain another one.
    pub system_language: Language,
    /// Renders without a graphics card.
    pub software: bool,
}

/// Which files have to be written.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Unsaved {
    pub settings: bool,
    pub profile: bool,
    pub collection: bool,
    pub library: bool,
    /// Time of the first and the last change.
    pub since: Option<(Instant, Instant)>,
}

pub(crate) struct State {
    pub settings: AppSettings,
    pub profile: Profile,
    pub keys_saved: Vec<StreamServer>,
    pub collection: Arc<SceneCollection>,
    pub history: History,
    pub library: Library,
    pub encoders: EncoderOverview,
    pub hotkey_problems: Vec<HotkeyProblem>,
    /// A key combination is being chosen, so none of them may do anything.
    pub hotkeys_suspended: bool,
    pub unsaved: Unsaved,
    /// Position of the preview inside the window.
    pub preview: (i32, i32, Size),
    pub minimized: bool,
    pub window: Option<isize>,
    pub load: Option<SystemLoad>,
    pub free_bytes: Option<u64>,
    /// Files that notices refer to.
    pub files: Vec<PathBuf>,
    /// The plugin that the user is asked about.
    pub plugin_choice: Option<PathBuf>,
}

impl State {
    pub fn profile_state(&self) -> Box<ProfileState> {
        Box::new(ProfileState {
            profile: self.profile.clone(),
            stream_keys_saved: self.keys_saved.clone(),
        })
    }

    pub fn scene_state(&self) -> Box<SceneState> {
        Box::new(SceneState {
            collection: (*self.collection).clone(),
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        })
    }

    /// Marks files for saving. They are written after a short pause.
    pub fn touch(&mut self, mark: impl FnOnce(&mut Unsaved)) {
        mark(&mut self.unsaved);
        let time = Instant::now();
        let first = self.unsaved.since.map_or(time, |(first, _)| first);
        self.unsaved.since = Some((first, time));
    }
}

pub(crate) struct Events {
    revision: AtomicU64,
    host: Arc<dyn Host>,
    /// Messages from before the window was ready.
    early: Mutex<Option<Vec<Notice>>>,
}

impl Events {
    pub fn send(&self, change: Change) {
        let revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.host.event(AppEvent { revision, change });
    }

    pub fn notice(&self, notice: Notice) {
        if let Some(early) = &mut *self.early.lock() {
            early.push(notice);
            return;
        }
        self.send(Change::Notice(notice));
    }

    pub fn tell(&self, level: NoticeLevel, message: impl Into<String>) {
        self.notice(Notice {
            level,
            message: message.into(),
            detail: None,
            action: None,
        });
    }

    pub fn error(&self, error: &Error) {
        tracing::error!(error = %error.log_line(), "shown to the user");
        self.notice(Notice {
            level: NoticeLevel::Error,
            message: error.message.clone(),
            detail: error.detail.as_deref().map(recadra_diagnostics::redact),
            action: None,
        });
    }
}

pub struct Studio {
    pub(crate) store: ProjectStore,
    pub(crate) log: LogBuffer,
    pub(crate) host: Arc<dyn Host>,
    pub(crate) secrets: Box<dyn SecretStore>,
    pub(crate) probe: Arc<Probe>,
    pub(crate) info: AppInfo,
    pub(crate) events: Events,
    pub(crate) state: Mutex<State>,
    /// Held while files are written, so that they are written in order.
    pub(crate) saving: Mutex<()>,
    pub(crate) save_failed: AtomicBool,
    pub(crate) jobs: Mutex<Vec<RunningJob>>,
    pub(crate) pictures: Turns,
    pub(crate) hotkeys: Mutex<Option<GlobalHotkeys>>,
    pub(crate) tasks: Sender<Task>,
    pub(crate) stopping: AtomicBool,
    pub(crate) plugins: Arc<PluginHost>,
    // Before the engine, because all of them need it until their end.
    pub(crate) recorder: Recorder,
    pub(crate) streamer: Streamer,
    pub(crate) replay: Replay,
    pub(crate) engine: Arc<Engine>,
    pub(crate) me: Weak<Studio>,
    _watcher: Option<AudioDeviceWatcher>,
}

/// Where monitored sources are played. An empty id follows the default device of Windows.
fn monitor_target(settings: &AppSettings) -> Option<MonitorTarget> {
    let id = settings.monitor_device_id.as_ref()?;
    Some(MonitorTarget {
        device: Some(id.clone()).filter(|id| !id.is_empty()),
    })
}

impl Studio {
    /// Restores the last session and starts capturing.
    pub fn start(options: Options) -> Result<Arc<Self>> {
        init_com();
        let Options {
            paths,
            log,
            host,
            secrets,
            probe,
            system_language,
            software,
        } = options;
        // As long as the settings do not contain another one.
        set_language(system_language);
        let portable = paths.portable;
        let (plugins_dir, logs_dir) = (paths.plugins_dir(), paths.logs_dir());
        let store = ProjectStore::new(paths);
        let taken_over = crate::former::take_over(&store, secrets.as_ref());
        let restored = store.restore()?;
        let (mut settings, mut library) = (restored.settings, restored.library);

        let search = SearchPaths {
            custom: settings.ffmpeg_dir.as_ref().map(PathBuf::from),
            allow_path: settings.allow_path_ffmpeg,
        };
        let (ffmpeg, ffmpeg_problem) = match recadra_ffmpeg::load(&search) {
            Ok(ffmpeg) => (Some(ffmpeg.info().clone()), None),
            Err(e) => {
                tracing::error!(error = %e.log_line(), "FFmpeg is missing");
                (None, Some(e.message))
            }
        };
        let info = AppInfo {
            version: APP_VERSION.into(),
            system_language,
            portable,
            ffmpeg,
            ffmpeg_problem,
        };

        let events = Events {
            revision: AtomicU64::new(0),
            host: host.clone(),
            early: Mutex::new(Some(Vec::new())),
        };
        if let Some(notice) = taken_over {
            events.notice(notice);
        }
        for note in restored.notes {
            events.tell(NoticeLevel::Warning, note);
        }
        for entry in library.mark_interrupted() {
            let name = shell::file_name(Path::new(&entry.path));
            events.notice(Notice {
                level: NoticeLevel::Warning,
                message: format!("The recording {name} was interrupted and may be incomplete."),
                detail: None,
                action: Some(NoticeAction::RepairRecording {
                    recording: entry.id,
                }),
            });
        }
        let mut files = Vec::new();
        if let Some(report) = crash_reports(&logs_dir).into_iter().next() {
            let name = Some(shell::file_name(&report));
            if settings.last_crash_report != name {
                settings.last_crash_report = name;
                events.notice(Notice {
                    level: NoticeLevel::Warning,
                    message: "There was an internal error last time. A report was saved on \
                              this computer. Nothing was sent."
                        .into(),
                    detail: None,
                    action: Some(NoticeAction::RevealFile { file: 0 }),
                });
                files.push(report);
            }
        }

        let plugins = PluginHost::open(&plugins_dir, &settings.enabled_plugins);
        let collection = Arc::new(restored.collection);
        let engine = Arc::new(Engine::start(EngineOptions {
            video: restored.profile.video.clone(),
            audio: restored.profile.audio.clone(),
            adapter: settings.graphics_adapter.clone(),
            software,
            collection: collection.clone(),
            plugins: plugins.factory(),
            browser_data: store.paths().browser_dir(),
        })?);
        engine.set_monitor(monitor_target(&settings));

        let keys_saved = saved_keys(&restored.profile.id, secrets.as_ref(), &events);
        let mut state = State {
            settings,
            profile: restored.profile,
            keys_saved,
            collection,
            history: History::default(),
            library,
            encoders: EncoderOverview::default(),
            hotkey_problems: Vec::new(),
            hotkeys_suspended: false,
            unsaved: Unsaved::default(),
            preview: (0, 0, Size::new(0, 0)),
            minimized: false,
            window: None,
            load: None,
            free_bytes: None,
            files,
            plugin_choice: None,
        };
        state.touch(|u| (u.settings, u.library) = (true, true));

        let (tasks, queue) = unbounded();
        // Both run on threads that must not wait, so the work happens elsewhere.
        let presses = tasks.clone();
        let hotkeys = GlobalHotkeys::start(move |combo| {
            let _ = presses.send(Task::Pressed(combo));
        })
        .inspect_err(|e| events.error(e))
        .ok();
        let devices = tasks.clone();
        let watcher = AudioDeviceWatcher::new(move |_| {
            let _ = devices.send(Task::DevicesChanged);
        })
        .inspect_err(|e| tracing::warn!(error = %e.log_line(), "no device notifications"))
        .ok();

        let studio = Arc::new_cyclic(|me: &Weak<Self>| {
            let (for_recorder, for_streamer, for_replay) = (me.clone(), me.clone(), me.clone());
            let recorder = Recorder::new(engine.clone(), move |event| {
                if let Some(studio) = for_recorder.upgrade() {
                    studio.on_recording(event);
                }
            });
            let streamer = Streamer::new(engine.clone(), move |event| {
                if let Some(studio) = for_streamer.upgrade() {
                    studio.on_streaming(event);
                }
            });
            let replay = Replay::new(engine.clone(), move |error| {
                if let Some(studio) = for_replay.upgrade() {
                    studio.on_replay_end(error);
                }
            });
            Self {
                store,
                log,
                host,
                secrets,
                probe,
                info,
                events,
                state: Mutex::new(state),
                saving: Mutex::new(()),
                save_failed: AtomicBool::new(false),
                jobs: Mutex::default(),
                pictures: Turns::default(),
                hotkeys: Mutex::new(hotkeys),
                tasks,
                stopping: AtomicBool::new(false),
                plugins,
                recorder,
                streamer,
                replay,
                engine,
                me: me.clone(),
                _watcher: watcher,
            }
        });
        studio.apply_hotkeys(&mut studio.state.lock());
        studio.start_background(queue)?;
        studio.test_encoders(false);
        Ok(studio)
    }

    /// Everything the user interface needs at the start.
    pub fn snapshot(&self) -> Result<Snapshot> {
        let mut state = self.state.lock();
        // The page may have been loaded again while a key combination was chosen.
        if std::mem::take(&mut state.hotkeys_suspended) {
            self.apply_hotkeys(&mut state);
        }
        let notices = self.events.early.lock().take().unwrap_or_default();
        Ok(Snapshot {
            revision: self.events.revision.load(Ordering::Acquire),
            app: self.info.clone(),
            settings: state.settings.clone(),
            profile: *state.profile_state(),
            profiles: self.store.profiles(),
            scenes: *state.scene_state(),
            collections: self.store.collections(),
            library: state.library.clone(),
            encoders: state.encoders.clone(),
            plugins: self.plugins.list(),
            hotkeys: state.hotkey_problems.clone(),
            notices,
        })
    }

    pub fn status(&self) -> Result<AppStatus> {
        let (load, free_bytes) = {
            let state = self.state.lock();
            (state.load, state.free_bytes)
        };
        Ok(AppStatus {
            engine: self.engine.status(),
            recorder: self.recorder.status(),
            streamer: self.streamer.status(),
            replay: self.replay.status(),
            load,
            free_bytes,
            jobs: self.jobs.lock().iter().map(RunningJob::info).collect(),
        })
    }

    /// Sound levels since the previous call.
    pub fn levels(&self) -> Result<LevelReport> {
        Ok(self.engine.levels())
    }

    // Scenes

    pub(crate) fn replace_collection(&self, state: &mut State, collection: SceneCollection) {
        state.collection = Arc::new(collection);
        state.touch(|u| u.collection = true);
        self.engine.set_collection(state.collection.clone());
        self.events.send(Change::Scenes(state.scene_state()));
    }

    /// Changes scenes or sources.
    pub fn edit(&self, edit: Edit) -> Result<Edited> {
        let mut state = self.state.lock();
        let mut collection = (*state.collection).clone();
        let key = edit.merge_key();
        let edited = edit.apply(&mut collection, state.profile.video.base)?;
        if collection != *state.collection {
            let before = state.collection.clone();
            state.history.record(before, key);
            self.replace_collection(&mut state, collection);
        }
        Ok(edited)
    }

    /// Adds image and media files that were dropped on the window to the current scene.
    pub fn add_files(&self, paths: &[PathBuf]) {
        for path in paths {
            let text = path.display().to_string();
            let kind = if IMAGES.matches(path) {
                SourceKind::Image(ImageSettings { path: text })
            } else if MEDIA.matches(path) {
                SourceKind::Media(MediaSettings {
                    path: text,
                    ..Default::default()
                })
            } else {
                let name = shell::file_name(path);
                self.events.tell(
                    NoticeLevel::Warning,
                    format!("{name} is not an image, video or sound that can be added."),
                );
                continue;
            };
            let name = path.file_stem().map(|n| n.to_string_lossy().into_owned());
            let scene = self.state.lock().collection.current_scene.clone();
            let name = name.unwrap_or_default();
            let edit = Edit::AddSource {
                scene,
                name,
                kind,
                transform: None,
            };
            if let Err(e) = self.edit(edit) {
                self.events.error(&e);
            }
        }
    }

    pub fn undo(&self) -> Result<()> {
        self.travel(History::undo)
    }

    pub fn redo(&self) -> Result<()> {
        self.travel(History::redo)
    }

    fn travel(
        &self,
        step: impl FnOnce(&mut History, &Arc<SceneCollection>) -> Option<Arc<SceneCollection>>,
    ) -> Result<()> {
        let mut state = self.state.lock();
        let current = state.collection.clone();
        if let Some(target) = step(&mut state.history, &current) {
            let mut target = (*target).clone();
            // Undoing a change must not switch the scene that viewers see.
            let _ = target.set_current_scene(&current.current_scene);
            self.replace_collection(&mut state, target);
        }
        Ok(())
    }

    /// Shows another scene with the chosen transition.
    pub fn switch_scene(&self, scene: SceneId) -> Result<()> {
        let mut state = self.state.lock();
        self.switch_scene_locked(&mut state, &scene)
    }

    pub(crate) fn switch_scene_locked(&self, state: &mut State, scene: &SceneId) -> Result<()> {
        if state.collection.current_scene == *scene {
            return Ok(());
        }
        let mut collection = (*state.collection).clone();
        collection.set_current_scene(scene)?;
        let transition = collection.transition;
        self.replace_collection(state, collection);
        self.engine.switch_scene(scene.clone(), transition);
        Ok(())
    }

    pub fn control_media(&self, source: SourceId, action: MediaControl) -> Result<()> {
        self.engine.control_media(source, action);
        Ok(())
    }

    /// Opens a source again, for example after a device was connected.
    pub fn reopen_source(&self, source: SourceId) -> Result<()> {
        self.engine.reopen_source(source);
        Ok(())
    }

    // Settings

    /// Replaces the settings of the application.
    pub fn set_settings(&self, mut settings: AppSettings) -> Result<()> {
        settings.validate()?;
        let mut state = self.state.lock();
        // These have commands of their own.
        let old = &state.settings;
        settings.active_profile = old.active_profile.clone();
        settings.active_collection = old.active_collection.clone();
        settings.enabled_plugins = old.enabled_plugins.clone();
        settings.window = old.window;
        settings
            .last_crash_report
            .clone_from(&old.last_crash_report);
        if settings == *old {
            return Ok(());
        }
        if settings.graphics_adapter != old.graphics_adapter {
            self.engine.set_adapter(settings.graphics_adapter.clone())?;
        }
        let new_monitor = monitor_target(&settings) != monitor_target(old);
        let new_hotkeys = settings.hotkeys != old.hotkeys;
        let first_language = !old.setup_finished && settings.language != old.language;
        let language = settings.language.unwrap_or(self.info.system_language);
        if first_language {
            self.set_first_language(&mut state, language);
        } else {
            set_language(language);
        }
        state.settings = settings;
        state.touch(|u| u.settings = true);
        if new_monitor {
            self.engine.set_monitor(monitor_target(&state.settings));
        }
        self.apply_preview(&state);
        self.events
            .send(Change::Settings(Box::new(state.settings.clone())));
        if new_hotkeys {
            self.apply_hotkeys(&mut state);
        }
        drop(state);
        if first_language {
            self.update_lists();
        }
        Ok(())
    }

    // Window

    /// Connects the main window, which shows the preview behind its content.
    pub fn attach_window(&self, window: isize) {
        self.state.lock().window = Some(window);
        self.engine.attach_preview(window);
    }

    fn apply_preview(&self, state: &State) {
        let (x, y, size) = state.preview;
        let shown = state.settings.preview_enabled && !state.minimized;
        self.engine
            .set_preview_bounds(x, y, if shown { size } else { Size::new(0, 0) });
    }

    /// Position of the preview inside the window in physical pixels.
    pub fn set_preview_bounds(&self, x: i32, y: i32, size: Size) -> Result<()> {
        let mut state = self.state.lock();
        state.preview = (x, y, size);
        self.apply_preview(&state);
        Ok(())
    }

    /// Matches the parts of the window that are not drawn by the user interface to its
    /// theme: the area next to the picture, and the title bar with its text.
    pub fn set_window_colors(&self, surround: Rgba, title: Rgba, text: Rgba) -> Result<()> {
        self.engine.set_preview_surround(surround);
        if let Some(window) = self.state.lock().window {
            shell::color_title_bar(window, title, text);
        }
        Ok(())
    }

    /// Nothing is drawn for a minimized window.
    pub fn set_minimized(&self, minimized: bool) {
        let mut state = self.state.lock();
        if state.minimized != minimized {
            state.minimized = minimized;
            self.apply_preview(&state);
        }
    }

    pub fn theme(&self) -> Theme {
        self.state.lock().settings.theme
    }

    pub fn window_placement(&self) -> Option<WindowPlacement> {
        self.state.lock().settings.window
    }

    pub fn set_window_placement(&self, placement: WindowPlacement) {
        let mut state = self.state.lock();
        if state.settings.window != Some(placement) {
            state.settings.window = Some(placement);
            state.touch(|u| u.settings = true);
        }
    }

    /// Called when the window should close. Returns true if it may close now. Otherwise
    /// the user is asked.
    pub fn may_close(&self) -> bool {
        if self.is_stopping() || !self.is_working() {
            return true;
        }
        self.events.send(Change::CloseRequested);
        false
    }

    /// Ends the program. Recordings are completed first.
    pub fn quit(&self) -> Result<()> {
        self.shutdown();
        self.host.quit();
        Ok(())
    }
}
