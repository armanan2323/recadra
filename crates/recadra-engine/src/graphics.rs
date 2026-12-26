//! The graphics thread. It renders one picture per output frame, whatever the user
//! interface is doing.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use recadra_audio::{InputOrigin, MixInput, Mixer};
use recadra_core::thread::{MediaPriority, sleep_until};
use recadra_core::{Error, FrameRate, Result, Rgba, SceneId, Size, SourceId, Timestamp, now};
use recadra_devices::AudioFlow;
use recadra_encoding::{EncoderFamily, Session};
use recadra_project::VideoSettings;
use recadra_scenes::{SceneCollection, SourceKind, TransitionKind, TransitionSettings};
use recadra_video::{
    Gpu, GpuVendor, PreviewSurface, Renderer, TextRenderer, Texture, TextureFormat, read_pixels,
};
use serde::Serialize;
use ts_rs::TS;

use crate::engine::EngineOptions;
use crate::media::MediaControl;
use crate::outputs::{OutputId, Outputs, PictureFormat};
use crate::sources::{Context, SourceState, Sources};

/// How long a scene change waits for sources that are still starting.
const MAX_SWITCH_DELAY_NS: i64 = 400_000_000;

/// Pause between attempts to open the graphics device after it was lost.
const DEVICE_RETRY_NS: i64 = 1_000_000_000;

/// Time between two updates of the measurements.
const PUBLISH_NS: i64 = 200_000_000;

/// Without preview and outputs only every n-th frame is needed to watch the sources.
const IDLE_DIVIDER: u64 = 6;

/// Pixels of a finished picture, 4 bytes per pixel in the order BGRA.
pub struct Screenshot {
    pub size: Size,
    pub pixels: Vec<u8>,
}

pub enum Command {
    Collection(Arc<SceneCollection>),
    Switch {
        scene: SceneId,
        transition: TransitionSettings,
    },
    Video(VideoSettings),
    Adapter(Option<String>),
    Mixer(Arc<Mixer>),
    AttachPreview(isize),
    PreviewBounds {
        x: i32,
        y: i32,
        size: Size,
    },
    PreviewSurround(Rgba),
    Media {
        source: SourceId,
        action: MediaControl,
    },
    Reopen(SourceId),
    Screenshot(Sender<Result<Screenshot>>),
    Attach {
        id: OutputId,
        session: Arc<Session>,
        format: PictureFormat,
    },
    Pause {
        id: OutputId,
        paused: bool,
    },
    Detach(OutputId),
    Quit,
}

/// Measurements and states for the user interface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GraphicsStatus {
    /// Name of the graphics card in use. Empty while there is none.
    pub adapter: String,
    /// The encoders that this graphics card can have.
    #[serde(skip)]
    #[ts(skip)]
    pub encoders: Option<EncoderFamily>,
    /// Why there is no picture at all.
    pub problem: Option<String>,
    pub canvas: Size,
    /// The scene that is shown, or shown next during a transition.
    pub scene: Option<SceneId>,
    pub in_transition: bool,
    /// Frames per second that were handled in time.
    pub fps: f32,
    /// Average time to render a frame, including the wait for the graphics card.
    pub frame_ms: f32,
    /// Frames that were left out because rendering took too long.
    pub lagged: u64,
    pub sources: Vec<SourceState>,
    /// A display or a game is being captured, so the own window could become visible.
    pub captures_display: bool,
}

pub struct Shared {
    pub status: Mutex<GraphicsStatus>,
    /// The next frame.
    pub tick: AtomicU64,
}

struct Transition {
    from: SceneId,
    settings: TransitionSettings,
    /// Unknown while sources of the new scene are starting.
    start: Option<Timestamp>,
    deadline: Timestamp,
}

/// Everything that belongs to one graphics device.
struct Device {
    gpu: Gpu,
    renderer: Renderer,
    text: TextRenderer,
    /// The two scenes of a transition and the result.
    canvases: [Option<Texture>; 3],
    preview: Option<PreviewSurface>,
}

impl Device {
    fn open(adapter: Option<&str>) -> Result<Self> {
        let gpu = Gpu::open(adapter)?;
        Self::on(gpu)
    }

    fn on(gpu: Gpu) -> Result<Self> {
        let renderer = Renderer::new(&gpu)?;
        let text = TextRenderer::new(&gpu)?;
        Ok(Self {
            gpu,
            renderer,
            text,
            canvases: [None, None, None],
            preview: None,
        })
    }
}

#[derive(Default)]
struct Measure {
    since: Option<Timestamp>,
    frames: u32,
    busy_ns: i64,
}

pub struct Graphics {
    commands: Receiver<Command>,
    shared: Arc<Shared>,
    mixer: Arc<Mixer>,
    adapter: Option<String>,
    software: bool,
    device: Option<Device>,
    retry_device: Timestamp,
    problem: Option<Error>,
    window: Option<isize>,
    bounds: (i32, i32, Size),
    surround: Rgba,
    video: VideoSettings,
    /// Time of tick 0.
    origin: Timestamp,
    tick: u64,
    lagged: u64,
    collection: Arc<SceneCollection>,
    scene: SceneId,
    transition: Option<Transition>,
    sources: Sources,
    /// Scenes or settings changed, so sources and sound have to be compared.
    dirty: bool,
    outputs: Outputs,
    screenshots: Vec<Sender<Result<Screenshot>>>,
    measure: Measure,
}

impl Graphics {
    pub fn new(
        commands: Receiver<Command>,
        shared: Arc<Shared>,
        mixer: Arc<Mixer>,
        options: EngineOptions,
    ) -> Self {
        let EngineOptions {
            video,
            adapter,
            software,
            collection,
            browser_data,
            ..
        } = options;
        Self {
            commands,
            shared,
            mixer,
            adapter,
            software,
            device: None,
            retry_device: Timestamp(0),
            problem: None,
            window: None,
            bounds: (0, 0, Size::default()),
            surround: Rgba {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
            video,
            origin: now(),
            tick: 0,
            lagged: 0,
            scene: collection.current_scene.clone(),
            collection,
            transition: None,
            sources: Sources::new(browser_data),
            dirty: true,
            outputs: Outputs::default(),
            screenshots: Vec::new(),
            measure: Measure::default(),
        }
    }

    fn fps(&self) -> FrameRate {
        self.video.fps
    }

    /// Time at which the current frame is shown. Everything that moves is drawn for this
    /// moment, so it stays smooth when rendering starts a little early or late.
    fn tick_time(&self) -> Timestamp {
        self.origin
            .offset_ns(self.fps().frame_time_ns(self.tick as i64))
    }

    /// Skips frames whose time has passed. Outputs repeat the last picture for them.
    fn catch_up(&mut self) {
        let current = self.fps().frame_index_at(now() - self.origin).max(0) as u64;
        if current > self.tick {
            self.lagged += current - self.tick;
            self.tick = current;
        }
    }

    pub fn run(mut self) {
        recadra_devices::init_com();
        let _priority = MediaPriority::video();
        self.open_device();
        // Loading the graphics driver takes a while. Nothing was due before it was ready.
        (self.origin, self.tick) = (now(), 0);
        loop {
            sleep_until(self.tick_time());
            // After a delay, commands count from now on and not for a frame in the past.
            // The sound of that time may be encoded already.
            self.catch_up();
            while let Ok(command) = self.commands.try_recv() {
                if matches!(command, Command::Quit) {
                    return;
                }
                if let Err(e) = self.apply(command) {
                    self.report(e);
                }
            }
            self.catch_up();
            let start = now();
            self.shared.tick.store(self.tick, Ordering::Release);
            if let Err(e) = self.frame(self.tick_time()) {
                self.report(e);
            }
            self.publish(start);
            self.tick += 1;
        }
    }

    fn open_device(&mut self) {
        let opened = if self.software {
            Gpu::open_software().and_then(Device::on)
        } else {
            Device::open(self.adapter.as_deref())
        };
        match opened {
            Ok(device) => {
                self.problem = None;
                if let Err(e) = self.outputs.move_to(&device.gpu) {
                    tracing::error!(error = %e.log_line(), "outputs cannot continue");
                }
                self.device = Some(device);
                self.attach_preview();
                self.dirty = true;
            }
            Err(e) => {
                tracing::error!(error = %e.log_line(), "no graphics device");
                self.problem = Some(e);
                self.retry_device = now().offset_ns(DEVICE_RETRY_NS);
            }
        }
    }

    fn attach_preview(&mut self) {
        let (Some(device), Some(window)) = (&mut self.device, self.window) else {
            return;
        };
        // Only one surface can be attached to a window.
        device.preview = None;
        let (x, y, size) = self.bounds;
        let created = PreviewSurface::new(&device.gpu, window)
            .and_then(|mut p| p.set_bounds(&device.gpu, x, y, size).map(|()| p));
        match created {
            Ok(preview) => device.preview = Some(preview),
            Err(e) => tracing::error!(error = %e.log_line(), "the preview is not available"),
        }
    }

    /// Handles errors while rendering. A lost device is opened again.
    fn report(&mut self, error: Error) {
        let lost = self.device.as_ref().and_then(|d| d.gpu.lost_reason());
        let Some(reason) = lost else {
            tracing::warn!(error = %error.log_line(), "frame could not be rendered");
            return;
        };
        tracing::error!(error = %reason.log_line(), "graphics device lost");
        self.sources.close();
        self.device = None;
        self.problem = Some(reason);
        self.retry_device = now();
    }

    fn apply(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Collection(collection) => {
                let gone = |id: &SceneId| collection.scene(id).is_err();
                if self.transition.as_ref().is_some_and(|t| gone(&t.from)) {
                    self.transition = None;
                }
                if self.collection.id != collection.id || gone(&self.scene) {
                    self.scene = collection.current_scene.clone();
                    self.transition = None;
                }
                self.collection = collection;
                self.dirty = true;
            }
            Command::Switch { scene, transition } => self.switch(scene, transition),
            Command::Video(video) => {
                if video.fps != self.video.fps {
                    (self.origin, self.tick) = (now(), 0);
                }
                self.video = video;
                self.dirty = true;
            }
            Command::Adapter(adapter) => {
                if self.adapter != adapter {
                    self.adapter = adapter;
                    self.sources.close();
                    self.device = None;
                    self.open_device();
                }
            }
            Command::Mixer(mixer) => {
                self.mixer = mixer;
                self.dirty = true;
            }
            Command::AttachPreview(window) => {
                self.window = Some(window);
                self.attach_preview();
            }
            Command::PreviewBounds { x, y, size } => {
                self.bounds = (x, y, size);
                if let Some(Device {
                    gpu,
                    preview: Some(preview),
                    ..
                }) = &mut self.device
                {
                    preview.set_bounds(gpu, x, y, size)?;
                }
            }
            Command::PreviewSurround(color) => self.surround = color,
            Command::Media { source, action } => self.sources.control_media(&source, action),
            Command::Reopen(source) => {
                if let Some(device) = &self.device {
                    let interval_ns = self.video.fps.frame_duration_ns();
                    self.sources
                        .reopen(&source, &context(device, interval_ns, self.tick_time()));
                }
            }
            Command::Screenshot(reply) => self.screenshots.push(reply),
            Command::Attach {
                id,
                session,
                format,
            } => {
                let clock = (self.origin, self.video.fps);
                let result = match &self.device {
                    Some(Device { gpu, .. }) => {
                        self.outputs
                            .attach(gpu, id, session.clone(), format, clock, self.tick)
                    }
                    None => Err(Error::state("The graphics card is not available.")),
                };
                if let Err(e) = result {
                    session.abort(e);
                }
            }
            Command::Pause { id, paused } => {
                if let Some(session) = self.outputs.session(id) {
                    if paused {
                        session.pause(self.tick)
                    } else {
                        session.resume(self.tick)
                    }
                }
            }
            Command::Detach(id) => match &self.device {
                Some(device) => self.outputs.detach(&device.gpu, id, self.tick)?,
                None => {
                    if let Some(session) = self.outputs.session(id) {
                        session.stop(self.tick);
                    }
                }
            },
            Command::Quit => {}
        }
        Ok(())
    }

    fn switch(&mut self, scene: SceneId, settings: TransitionSettings) {
        if scene == self.scene || self.collection.scene(&scene).is_err() {
            return;
        }
        let time = now();
        let from = std::mem::replace(&mut self.scene, scene);
        let settings = if settings.duration_ms == 0 {
            TransitionSettings {
                kind: TransitionKind::Cut,
                ..settings
            }
        } else {
            settings
        };
        let deadline = time.offset_ns(MAX_SWITCH_DELAY_NS);
        self.transition = Some(Transition {
            from,
            settings,
            start: None,
            deadline,
        });
        self.dirty = true;
    }

    /// Sources that are needed now.
    fn active(&self) -> Vec<SourceId> {
        let mut active = self.collection.active_sources(&self.scene);
        if let Some(transition) = &self.transition {
            for id in self.collection.active_sources(&transition.from) {
                if !active.contains(&id) {
                    active.push(id);
                }
            }
        }
        active
    }

    /// Tells the mixer which sources to play.
    fn update_sound(&mut self, active: &[SourceId]) {
        let channels = self.mixer.channels();
        let mut inputs = Vec::new();
        for id in active {
            let Ok(source) = self.collection.source(id) else {
                continue;
            };
            let origin = match &source.kind {
                SourceKind::AudioInput(d) => InputOrigin::Device {
                    flow: AudioFlow::Input,
                    device: d.device_id.clone(),
                },
                SourceKind::AudioOutput(d) => InputOrigin::Device {
                    flow: AudioFlow::Output,
                    device: d.device_id.clone(),
                },
                SourceKind::Media(_) => InputOrigin::Stream(self.sources.timeline(id, channels)),
                _ => continue,
            };
            inputs.push(MixInput {
                id: id.clone(),
                origin,
                settings: source.audio,
                filters: source.filters.clone(),
            });
        }
        self.mixer.set_inputs(inputs);
    }

    fn frame(&mut self, time: Timestamp) -> Result<()> {
        if self.device.is_none() {
            if time >= self.retry_device {
                self.open_device();
            }
            for reply in self.screenshots.drain(..) {
                let _ = reply.send(Err(Error::state("There is no picture at the moment.")));
            }
            return Ok(());
        }
        if self.dirty {
            self.dirty = false;
            let active = self.active();
            self.update_sound(&active);
            if let Some(device) = &self.device {
                let cx = context(device, self.video.fps.frame_duration_ns(), time);
                self.sources
                    .update(&self.collection, &active, self.mixer.channels(), &cx);
            }
        }
        let Some(device) = &mut self.device else {
            return Ok(());
        };
        let previewing = device
            .preview
            .as_ref()
            .is_some_and(PreviewSurface::is_visible);
        let wanted = previewing
            || !self.outputs.is_empty()
            || !self.screenshots.is_empty()
            || self.transition.is_some();
        if !wanted && !self.tick.is_multiple_of(IDLE_DIVIDER) {
            return Ok(());
        }

        self.sources.poll(
            &self.collection,
            &context(device, self.video.fps.frame_duration_ns(), time),
        )?;

        // Which scenes are visible, and how far a transition is.
        let mut progress = None;
        let mut finished = false;
        if let Some(transition) = &mut self.transition {
            if transition.start.is_none() {
                let ready = self
                    .collection
                    .scene(&self.scene)
                    .is_ok_and(|s| self.sources.is_ready(s));
                if ready || time >= transition.deadline {
                    transition.start = Some(time);
                }
            }
            let kind = transition.settings.kind;
            progress = Some(match transition.start {
                None => 0.0,
                Some(_) if kind == TransitionKind::Cut => 1.0,
                Some(start) => {
                    let length = transition.settings.duration_ms.max(1) as f64 * 1e6;
                    ((time - start) as f64 / length) as f32
                }
            });
            finished = progress.is_some_and(|p| p >= 1.0);
        }
        if finished {
            // Sources of the previous scene are released with the next frame.
            (self.transition, progress) = (None, None);
            self.dirty = true;
        }

        let size = self.video.base;
        let Device {
            gpu,
            renderer,
            canvases,
            preview,
            ..
        } = device;
        for canvas in canvases.iter_mut() {
            if canvas.as_ref().is_some_and(|c| c.size() != size) {
                *canvas = None;
            }
        }
        let [first, second, mixed] = canvases;
        let draw = |slot: &mut Option<Texture>, scene: &SceneId| -> Result<()> {
            let canvas = match slot {
                Some(canvas) => canvas,
                None => slot.insert(Texture::target(gpu, size, TextureFormat::Bgra)?),
            };
            let layers = self
                .collection
                .scene(scene)
                .map(|s| self.sources.layers(s))
                .unwrap_or_default();
            renderer.compose(gpu, canvas, [0.0, 0.0, 0.0, 1.0], &layers)
        };
        let result = match (&self.transition, progress) {
            (Some(transition), Some(progress)) => {
                draw(first, &transition.from)?;
                if progress > 0.0 {
                    draw(second, &self.scene)?;
                }
                match (&*first, &*second) {
                    (Some(from), Some(to)) if progress > 0.0 => {
                        let target = match mixed {
                            Some(target) => target,
                            None => mixed.insert(Texture::target(gpu, size, TextureFormat::Bgra)?),
                        };
                        renderer.transition(
                            gpu,
                            target,
                            &from.picture(true),
                            &to.picture(true),
                            &transition.settings,
                            progress,
                        )?;
                        &*target
                    }
                    (Some(from), _) => from,
                    _ => return Ok(()),
                }
            }
            _ => {
                draw(first, &self.scene)?;
                match first {
                    Some(canvas) => &*canvas,
                    None => return Ok(()),
                }
            }
        };

        let picture = result.picture(true);
        self.outputs.submit(gpu, renderer, &picture, self.tick)?;
        for reply in self.screenshots.drain(..) {
            let shot = read_pixels(gpu, result).map(|pixels| Screenshot { size, pixels });
            let _ = reply.send(shot);
        }
        if let Some(preview) = preview.as_mut().filter(|p| p.is_visible()) {
            let view = preview.back_buffer(gpu)?;
            renderer.draw_preview(gpu, &view, preview.size(), &picture, self.surround)?;
            preview.present()?;
        }
        renderer.unbind(gpu);
        Ok(())
    }

    /// Publishes the shown scene with every frame and everything else a few times per
    /// second.
    fn publish(&mut self, start: Timestamp) {
        let time = now();
        let m = &mut self.measure;
        m.frames += 1;
        m.busy_ns += time - start;
        let since = *m.since.get_or_insert(start);
        let passed = time - since;
        let complete = passed >= PUBLISH_NS;
        if complete {
            self.outputs.remove_ended();
        }

        let mut status = self.shared.status.lock();
        if status.scene.as_ref() != Some(&self.scene) {
            status.scene = Some(self.scene.clone());
        }
        status.in_transition = self.transition.is_some();
        status.canvas = self.video.base;
        status.lagged = self.lagged;
        if !complete && self.tick > 2 {
            return;
        }
        if complete {
            status.fps = (m.frames as f64 * 1e9 / passed as f64) as f32;
            status.frame_ms = (m.busy_ns as f64 / m.frames as f64 / 1e6) as f32;
            *m = Measure {
                since: Some(time),
                ..Measure::default()
            };
        }
        let card = self.device.as_ref().map(|d| d.gpu.adapter());
        status.adapter = card.map(|a| a.name.clone()).unwrap_or_default();
        status.encoders = card.and_then(|a| match a.vendor {
            GpuVendor::Nvidia => Some(EncoderFamily::Nvenc),
            GpuVendor::Intel => Some(EncoderFamily::Qsv),
            GpuVendor::Amd => Some(EncoderFamily::Amf),
            GpuVendor::Microsoft | GpuVendor::Other => None,
        });
        status.problem = self.problem.as_ref().map(|e| e.message.clone());
        status.sources = self.sources.states();
        status.captures_display = self.sources.uses_display_capture();
    }
}

fn context(device: &Device, interval_ns: i64, time: Timestamp) -> Context<'_> {
    Context {
        gpu: &device.gpu,
        renderer: &device.renderer,
        text: &device.text,
        interval_ns,
        time,
    }
}
