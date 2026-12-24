//! The handle through which the application controls graphics, sound and outputs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded, unbounded};
use parking_lot::{Mutex, RwLock};
use rift_audio::mixer::{AudioInputState, MonitorState};
use rift_audio::{LevelReport, Mixer, MixerStats, MonitorTarget, PluginFactory};
use rift_core::{Error, ErrorKind, Result, Rgba, SceneId, Size, SourceId};
use rift_encoding::{
    AudioConfig, AudioTrack, Outcome, OutputFormat, PacketSink, Session, SessionConfig,
    SessionStatus, VideoConfig,
};
use rift_ffmpeg::VideoEncoderParams;
use rift_project::{
    AudioCodec, AudioMixSettings, ColorRangeSetting, ColorSpaceSetting, VideoSettings,
};
use rift_scenes::{SceneCollection, TransitionSettings};
use rift_video::{YuvFormat, YuvSpace};
use serde::Serialize;
use ts_rs::TS;

use crate::graphics::{Command, Graphics, GraphicsStatus, Screenshot, Shared};
use crate::media::MediaControl;
use crate::outputs::{OutputId, PictureFormat};

pub struct EngineOptions {
    pub video: VideoSettings,
    pub audio: AudioMixSettings,
    /// Name of the graphics card, or the default one.
    pub adapter: Option<String>,
    /// Render with the software device of Windows, for tests.
    pub software: bool,
    pub collection: Arc<SceneCollection>,
    pub plugins: Arc<PluginFactory>,
}

/// Snapshot for the user interface.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EngineStatus {
    pub graphics: GraphicsStatus,
    pub audio: Vec<AudioInputState>,
    pub monitor: Option<MonitorState>,
    pub mixer: MixerStats,
}

struct State {
    video: VideoSettings,
    audio: AudioMixSettings,
    monitor: Option<MonitorTarget>,
}

pub struct Engine {
    commands: Sender<Command>,
    shared: Arc<Shared>,
    mixer: RwLock<Arc<Mixer>>,
    plugins: Arc<PluginFactory>,
    state: Mutex<State>,
    next_output: AtomicU64,
    /// Outputs that exist at the moment.
    running: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Sound of an output.
pub struct AudioSpec {
    pub codec: AudioCodec,
    pub kbps: u32,
    /// Tracks of the mixer, counted from zero.
    pub tracks: Vec<usize>,
}

pub struct OutputRequest {
    /// For logs, such as "recording".
    pub name: &'static str,
    /// Size of the picture, or the output size of the profile.
    pub size: Option<Size>,
    pub audio: Option<AudioSpec>,
    pub sink: Box<dyn PacketSink>,
    /// Runs on a thread of the output after everything was written.
    pub on_end: Box<dyn FnOnce(&Outcome) + Send>,
}

/// A running output. It ends when this value is dropped.
pub struct Output {
    id: OutputId,
    session: Arc<Session>,
    commands: Sender<Command>,
    shared: Arc<Shared>,
    running: Arc<AtomicU64>,
    pub format: OutputFormat,
}

impl Output {
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn set_paused(&self, paused: bool) {
        self.send(Command::Pause {
            id: self.id,
            paused,
        });
    }

    /// Ends the output with the next frame. Writing finishes in the background.
    pub fn stop(&self) {
        self.send(Command::Detach(self.id));
    }

    /// Waits until everything was written.
    pub fn wait(&self, timeout: Duration) -> Option<Outcome> {
        self.session.wait(timeout)
    }

    pub fn outcome(&self) -> Option<Outcome> {
        self.session.outcome()
    }

    pub fn status(&self) -> SessionStatus {
        self.session
            .status(self.shared.tick.load(Ordering::Acquire))
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
        self.running.fetch_sub(1, Ordering::AcqRel);
    }
}

fn yuv_format(video: &VideoSettings) -> YuvFormat {
    YuvFormat {
        space: match video.color_space {
            ColorSpaceSetting::Bt709 => YuvSpace::Bt709,
            ColorSpaceSetting::Bt601 => YuvSpace::Bt601,
        },
        full_range: video.color_range == ColorRangeSetting::Full,
    }
}

impl Engine {
    pub fn start(options: EngineOptions) -> Result<Self> {
        options.video.validate()?;
        options.audio.validate()?;
        let channels = options.audio.channels.channels() as usize;
        let mixer = Arc::new(Mixer::start(channels, options.plugins.clone())?);
        let (commands, queue) = unbounded();
        let shared = Arc::new(Shared {
            status: Mutex::new(GraphicsStatus {
                canvas: options.video.base,
                scene: Some(options.collection.current_scene.clone()),
                ..GraphicsStatus::default()
            }),
            tick: AtomicU64::new(0),
        });
        let thread = {
            let (shared, mixer, video) = (shared.clone(), mixer.clone(), options.video.clone());
            let (adapter, software) = (options.adapter, options.software);
            let collection = options.collection;
            std::thread::Builder::new()
                .name("graphics".into())
                .spawn(move || {
                    Graphics::new(queue, shared, mixer, adapter, software, video, collection).run();
                })?
        };
        Ok(Self {
            commands,
            shared,
            mixer: RwLock::new(mixer),
            plugins: options.plugins,
            state: Mutex::new(State {
                video: options.video,
                audio: options.audio,
                monitor: None,
            }),
            next_output: AtomicU64::new(1),
            running: Arc::new(AtomicU64::new(0)),
            thread: Some(thread),
        })
    }

    fn send(&self, command: Command) {
        // Only fails after the thread ended, which happens at shutdown.
        let _ = self.commands.send(command);
    }

    /// True while there is a recording or a stream.
    pub fn is_busy(&self) -> bool {
        self.running.load(Ordering::Acquire) > 0
    }

    fn require_idle(&self, what: &str) -> Result<()> {
        if self.is_busy() {
            return Err(Error::state(format!(
                "Stop recording and streaming before changing {what}."
            )));
        }
        Ok(())
    }

    /// Applies changed scenes and sources. Unchanged sources continue undisturbed.
    pub fn set_collection(&self, collection: Arc<SceneCollection>) {
        self.send(Command::Collection(collection));
    }

    pub fn switch_scene(&self, scene: SceneId, transition: TransitionSettings) {
        self.send(Command::Switch { scene, transition });
    }

    pub fn set_video(&self, video: &VideoSettings) -> Result<()> {
        video.validate()?;
        let mut state = self.state.lock();
        if state.video != *video {
            self.require_idle("the video settings")?;
            state.video = video.clone();
            self.send(Command::Video(video.clone()));
        }
        Ok(())
    }

    pub fn set_audio(&self, audio: &AudioMixSettings) -> Result<()> {
        audio.validate()?;
        let mut state = self.state.lock();
        if state.audio.channels != audio.channels {
            self.require_idle("the speaker layout")?;
            let channels = audio.channels.channels() as usize;
            let mixer = Arc::new(Mixer::start(channels, self.plugins.clone())?);
            mixer.set_monitor(state.monitor.clone());
            *self.mixer.write() = mixer.clone();
            self.send(Command::Mixer(mixer));
        } else if state.audio.sample_rate != audio.sample_rate {
            self.require_idle("the sample rate")?;
        }
        state.audio = audio.clone();
        Ok(())
    }

    pub fn set_adapter(&self, adapter: Option<String>) -> Result<()> {
        self.require_idle("the graphics card")?;
        self.send(Command::Adapter(adapter));
        Ok(())
    }

    /// Chooses the device for listening to sources, or turns it off.
    pub fn set_monitor(&self, target: Option<MonitorTarget>) {
        self.state.lock().monitor = target.clone();
        self.mixer.read().set_monitor(target);
    }

    /// Applies installed, updated or switched off plugins to all sources.
    pub fn reload_plugins(&self) {
        self.mixer.read().reload_plugins();
    }

    /// Shows the canvas in a window of this process, behind its web content.
    pub fn attach_preview(&self, window: isize) {
        self.send(Command::AttachPreview(window));
    }

    /// Position of the preview inside the window in physical pixels. An empty size hides
    /// it.
    pub fn set_preview_bounds(&self, x: i32, y: i32, size: Size) {
        self.send(Command::PreviewBounds { x, y, size });
    }

    /// Color next to the canvas.
    pub fn set_preview_surround(&self, color: Rgba) {
        self.send(Command::PreviewSurround(color));
    }

    pub fn control_media(&self, source: SourceId, action: MediaControl) {
        self.send(Command::Media { source, action });
    }

    /// Opens a source again, for example after a device was connected.
    pub fn reopen_source(&self, source: SourceId) {
        self.send(Command::Reopen(source));
    }

    /// The current picture without preview elements.
    pub fn screenshot(&self) -> Result<Screenshot> {
        let (tx, rx) = bounded(1);
        self.send(Command::Screenshot(tx));
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| {
            Error::new(
                ErrorKind::Timeout,
                "The graphics card did not deliver a picture in time.",
            )
        })?
    }

    /// Format in which outputs receive their pictures.
    pub fn output_format(&self, size: Option<Size>) -> OutputFormat {
        let video = &self.state.lock().video;
        let format = self.picture_format(video, size);
        OutputFormat {
            size: format.size,
            fps: video.fps,
            color: format.color(),
        }
    }

    fn picture_format(&self, video: &VideoSettings, size: Option<Size>) -> PictureFormat {
        PictureFormat {
            size: size.unwrap_or(video.output),
            yuv: yuv_format(video),
            filter: video.downscale_filter,
        }
    }

    /// Starts a recording or a stream. Opens encoders and files, so it can take a moment
    /// and must not run on a thread of the user interface.
    ///
    /// `encoders` creates the settings to try for the given format.
    pub fn start_output(
        &self,
        request: OutputRequest,
        encoders: impl FnOnce(OutputFormat) -> Result<Vec<VideoEncoderParams>>,
    ) -> Result<Output> {
        let (format, picture, audio) = {
            let state = self.state.lock();
            // Counted while the settings are locked, so that they cannot change any more.
            self.running.fetch_add(1, Ordering::AcqRel);
            let picture = self.picture_format(&state.video, request.size);
            let format = OutputFormat {
                size: picture.size,
                fps: state.video.fps,
                color: picture.color(),
            };
            (format, picture, state.audio.clone())
        };
        let started = self.open_session(request, format, &audio, encoders);
        let session = match started {
            Ok(session) => Arc::new(session),
            Err(e) => {
                self.running.fetch_sub(1, Ordering::AcqRel);
                return Err(e);
            }
        };
        let id = OutputId(self.next_output.fetch_add(1, Ordering::Relaxed));
        self.send(Command::Attach {
            id,
            session: session.clone(),
            format: picture,
        });
        Ok(Output {
            id,
            session,
            commands: self.commands.clone(),
            shared: self.shared.clone(),
            running: self.running.clone(),
            format,
        })
    }

    fn open_session(
        &self,
        request: OutputRequest,
        format: OutputFormat,
        audio: &AudioMixSettings,
        encoders: impl FnOnce(OutputFormat) -> Result<Vec<VideoEncoderParams>>,
    ) -> Result<Session> {
        let mixer = self.mixer.read().clone();
        let audio = request.audio.map(|spec| {
            let title = |index: usize| {
                audio
                    .track_names
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("Track {}", index + 1))
            };
            AudioConfig {
                codec: spec.codec,
                kbps: spec.kbps,
                sample_rate: audio.sample_rate,
                channels: mixer.channels(),
                tracks: spec
                    .tracks
                    .into_iter()
                    .map(|index| AudioTrack {
                        index,
                        title: title(index),
                    })
                    .collect(),
                blocks: mixer.subscribe(),
            }
        });
        let config = SessionConfig {
            name: request.name,
            video: VideoConfig {
                candidates: encoders(format)?,
            },
            audio,
        };
        Session::open(config, request.sink, request.on_end)
    }

    /// Sound levels since the previous call.
    pub fn levels(&self) -> LevelReport {
        self.mixer.read().levels()
    }

    pub fn status(&self) -> EngineStatus {
        let mixer = self.mixer.read();
        EngineStatus {
            graphics: self.shared.status.lock().clone(),
            audio: mixer.inputs(),
            monitor: mixer.monitor(),
            mixer: mixer.stats(),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
