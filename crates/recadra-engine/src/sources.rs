//! Opens the sources of the shown scenes and keeps their newest pictures.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use recadra_audio::Timeline;
use recadra_capture::VideoInput;
use recadra_core::{Error, ErrorKind, InputStatus, Result, Rgba, Size, SourceId, Timestamp};
use recadra_scenes::source::{ColorSettings, TextSettings};
use recadra_scenes::{Scene, SceneCollection, SourceKind};
use recadra_video::{
    EffectChain, Gpu, Layer, Picture, Renderer, TextRenderer, Texture, TextureFormat,
};
use serde::Serialize;
use ts_rs::TS;

use crate::media::{MediaControl, MediaInput, MediaStatus};

/// Sources stay open for a while after they were hidden, so that switching back and
/// forth between scenes is smooth.
const LINGER_NS: i64 = 5_000_000_000;

/// Pause before a source that failed is opened again.
const RETRY_NS: i64 = 2_000_000_000;

/// State of a source for the user interface.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SourceState {
    pub source: SourceId,
    pub status: InputStatus,
    /// Size of the picture before cropping and scaling.
    pub size: Option<Size>,
    pub media: Option<MediaStatus>,
}

enum Input {
    Video(Box<dyn VideoInput>),
    Media(Box<MediaInput>),
    /// The picture only changes together with the settings.
    Still,
}

enum Content {
    Opening(Receiver<Result<Input>>),
    Open(Input),
    Failed { error: Error, retry: Timestamp },
}

struct Problem {
    reason: String,
    /// For the log.
    line: String,
}

struct Slot {
    kind: SourceKind,
    content: Content,
    picture: Option<Picture>,
    effects: EffectChain,
    /// The picture after all filters.
    output: Option<Picture>,
    /// Since when the source is not needed.
    hidden: Option<Timestamp>,
    /// The last problem, until there is a picture again. Failed sources are opened again
    /// every few seconds, which must neither fill the log nor look like a change.
    problem: Option<Problem>,
}

pub struct Sources {
    slots: HashMap<SourceId, Slot>,
    timelines: HashMap<SourceId, Arc<Timeline>>,
    browser_data: PathBuf,
}

/// What the sources need for opening and drawing.
pub struct Context<'a> {
    pub gpu: &'a Gpu,
    pub renderer: &'a Renderer,
    pub text: &'a TextRenderer,
    /// Duration of an output frame.
    pub interval_ns: i64,
    /// Time at which the output frame is shown.
    pub time: Timestamp,
}

fn color_picture(gpu: &Gpu, settings: &ColorSettings) -> Result<Picture> {
    let Rgba { r, g, b, a } = settings.color;
    // Colors are multiplied by alpha, like all pictures with transparency.
    let scale = |v: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    let pixels = [scale(b), scale(g), scale(r), a].repeat(16);
    let texture = Texture::from_pixels(gpu, Size::new(4, 4), TextureFormat::Bgra, &pixels, 16)?;
    Ok(Picture {
        size: settings.size,
        uniform: true,
        ..texture.picture(a == 255)
    })
}

fn text_picture(cx: &Context<'_>, settings: &TextSettings) -> Result<Option<Picture>> {
    Ok(cx.text.render(cx.gpu, settings)?.map(|t| t.picture(false)))
}

/// Media settings that can change without opening the file again.
fn same_media(a: &SourceKind, b: &SourceKind) -> bool {
    matches!((a, b), (SourceKind::Media(a), SourceKind::Media(b)) if a.path == b.path)
}

/// Closes a device or file without delaying the graphics thread.
fn close(content: Content) {
    if matches!(
        content,
        Content::Open(Input::Video(_)) | Content::Opening(_)
    ) {
        let closer = std::thread::Builder::new().name("source closer".into());
        // If no thread can be started, the closure and its content are dropped here.
        let _ = closer.spawn(move || drop(content));
    }
}

impl Slot {
    /// Opens a source on a thread of its own. `old` is closed before, because devices can
    /// only be used once.
    fn open(
        kind: &SourceKind,
        timeline: Option<Arc<Timeline>>,
        old: Option<Content>,
        browser_data: &Path,
        cx: &Context<'_>,
    ) -> Content {
        match kind {
            SourceKind::Color(_) | SourceKind::Text(_) => {
                if let Some(old) = old {
                    close(old);
                }
                return Content::Open(Input::Still);
            }
            _ => {}
        }
        // Opening devices and files can take seconds.
        let (tx, rx) = bounded(1);
        let (gpu, kind, browser_data) = (cx.gpu.clone(), kind.clone(), browser_data.to_owned());
        let frames = (cx.time, cx.interval_ns);
        let started = std::thread::Builder::new()
            .name("source opener".into())
            .spawn(move || {
                recadra_devices::init_com();
                drop(old);
                let result = match (&kind, timeline) {
                    (SourceKind::Media(settings), Some(timeline)) => {
                        MediaInput::open(settings, timeline, frames)
                            .map(|m| Input::Media(Box::new(m)))
                    }
                    _ => match recadra_capture::open_input(&gpu, &kind, &browser_data) {
                        Some(input) => input.map(Input::Video),
                        None => Err(Error::unsupported("This type of source is not available.")),
                    },
                };
                // The receiver is gone when the source was removed in the meantime.
                let _ = tx.send(result);
            });
        match started {
            Ok(_) => Content::Opening(rx),
            Err(e) => Content::Failed {
                error: e.into(),
                retry: cx.time.offset_ns(RETRY_NS),
            },
        }
    }

    fn fail(&mut self, id: &SourceId, error: Error, cx: &Context<'_>) {
        let line = error.log_line();
        if self.problem.as_ref().is_none_or(|p| p.line != line) {
            tracing::info!(source = %id, error = line, "source is not available");
            self.problem = Some(Problem {
                reason: error.message.clone(),
                line,
            });
        }
        // The last picture would look as if the source was still working.
        (self.picture, self.output) = (None, None);
        self.content = Content::Failed {
            error,
            retry: cx.time.offset_ns(RETRY_NS),
        };
    }

    /// Gets the newest picture. Errors of the graphics device are returned, all others
    /// belong to this source.
    fn poll(&mut self, id: &SourceId, cx: &Context<'_>) -> Result<()> {
        if let Content::Opening(result) = &self.content {
            match result.try_recv() {
                Ok(Ok(input)) => self.content = Content::Open(input),
                Ok(Err(e)) => self.fail(id, e, cx),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.fail(id, Error::internal("The source could not be opened."), cx);
                }
            }
        }
        let polled = match &mut self.content {
            Content::Open(Input::Video(input)) => input.poll(cx.gpu, cx.renderer),
            Content::Open(Input::Media(input)) => input.poll(cx.gpu, cx.renderer, cx.time),
            Content::Open(Input::Still) if self.picture.is_none() => match &self.kind {
                SourceKind::Color(settings) => color_picture(cx.gpu, settings).map(Some),
                SourceKind::Text(settings) => text_picture(cx, settings),
                _ => Ok(None),
            },
            _ => return Ok(()),
        };
        match polled {
            Ok(Some(picture)) => {
                self.picture = Some(picture);
                if self.problem.take().is_some() {
                    tracing::info!(source = %id, "source is available again");
                }
            }
            // Something else may be shown until a source delivers its first picture.
            Ok(None) => {
                let waiting = matches!(&self.content, Content::Open(Input::Video(i))
                    if matches!(i.status(), InputStatus::Waiting { .. } | InputStatus::Failed { .. }));
                if waiting {
                    self.picture = None;
                }
            }
            Err(e) if e.kind == ErrorKind::DeviceLost && cx.gpu.lost_reason().is_some() => {
                return Err(e);
            }
            Err(e) => {
                self.fail(id, e, cx);
            }
        }
        Ok(())
    }

    fn status(&self) -> InputStatus {
        match &self.content {
            Content::Opening(_) => match &self.problem {
                Some(problem) => InputStatus::Failed {
                    reason: problem.reason.clone(),
                },
                None => InputStatus::Starting,
            },
            Content::Open(Input::Video(input)) => input.status(),
            Content::Open(Input::Media(input)) => input.status(),
            Content::Open(Input::Still) => InputStatus::Live,
            Content::Failed { error, .. } => InputStatus::Failed {
                reason: error.message.clone(),
            },
        }
    }
}

impl Sources {
    /// `browser_data` is the folder for the data of web pages.
    pub fn new(browser_data: PathBuf) -> Self {
        Self {
            slots: HashMap::new(),
            timelines: HashMap::new(),
            browser_data,
        }
    }

    /// Buffer for the sound of a media source. It exists before the file is opened, so
    /// that the mixer can be connected at any time.
    pub fn timeline(&mut self, id: &SourceId, channels: usize) -> Arc<Timeline> {
        let known = self.timelines.get(id).filter(|t| t.channels() == channels);
        match known {
            Some(timeline) => timeline.clone(),
            None => {
                let timeline = Arc::new(Timeline::new(channels));
                self.timelines.insert(id.clone(), timeline.clone());
                timeline
            }
        }
    }

    /// Opens and closes sources, so that all of `active` are running.
    pub fn update(
        &mut self,
        collection: &SceneCollection,
        active: &[SourceId],
        channels: usize,
        cx: &Context<'_>,
    ) {
        for id in active {
            let Ok(source) = collection.source(id) else {
                continue;
            };
            if !source.kind.has_video() {
                continue;
            }
            let restart = matches!(&source.kind, SourceKind::Media(m) if m.restart_when_shown);
            if let Some(slot) = self.slots.get_mut(id) {
                if slot.hidden.take().is_some()
                    && let Content::Open(Input::Media(media)) = &mut slot.content
                {
                    if restart {
                        (slot.picture, slot.output) = (None, None);
                    }
                    media.show(restart);
                }
                if slot.kind == source.kind {
                    continue;
                }
                if same_media(&slot.kind, &source.kind)
                    && let (Content::Open(Input::Media(media)), SourceKind::Media(m)) =
                        (&slot.content, &source.kind)
                {
                    media.set_looping(m.looping);
                    slot.kind = source.kind.clone();
                    continue;
                }
                if let Content::Open(Input::Video(input)) = &mut slot.content
                    && input.update(&source.kind)
                {
                    slot.kind = source.kind.clone();
                    continue;
                }
            }
            let is_media = matches!(source.kind, SourceKind::Media(_));
            let timeline = is_media.then(|| self.timeline(id, channels));
            let (old, picture, output) = match self.slots.remove(id) {
                // The old picture stays visible until there is a new one.
                Some(old) if old.kind.type_id() == source.kind.type_id() => {
                    (Some(old.content), old.picture, old.output)
                }
                Some(old) => (Some(old.content), None, None),
                None => (None, None, None),
            };
            let still = matches!(source.kind, SourceKind::Color(_) | SourceKind::Text(_));
            let slot = Slot {
                content: Slot::open(&source.kind, timeline, old, &self.browser_data, cx),
                kind: source.kind.clone(),
                picture: picture.filter(|_| !still),
                effects: EffectChain::default(),
                output,
                hidden: None,
                problem: None,
            };
            self.slots.insert(id.clone(), slot);
        }
        for (id, slot) in &mut self.slots {
            if !active.contains(id) && slot.hidden.is_none() {
                slot.hidden = Some(cx.time);
                match &mut slot.content {
                    Content::Open(Input::Media(media)) => media.hide(),
                    Content::Open(Input::Video(input)) => input.hide(),
                    _ => {}
                }
            }
        }
        let exists = |id: &SourceId| collection.source(id).is_ok();
        for (_, slot) in self.slots.extract_if(|id, _| !exists(id)) {
            close(slot.content);
        }
        self.timelines.retain(|id, _| exists(id));
    }

    /// Gets new pictures, applies filters, retries failed sources and closes those that
    /// were not needed for a while.
    pub fn poll(&mut self, collection: &SceneCollection, cx: &Context<'_>) -> Result<()> {
        let expired = |slot: &Slot| {
            let linger = match &slot.kind {
                // Files and pages that go on later must stay as they are.
                SourceKind::Media(m) if !m.restart_when_shown => return false,
                SourceKind::Browser(b) if !b.reload_when_shown => return false,
                // The page is loaded again even if it is only hidden for a moment.
                SourceKind::Browser(_) => 0,
                _ => LINGER_NS,
            };
            slot.hidden.is_some_and(|since| cx.time - since >= linger)
        };
        for (id, slot) in self.slots.extract_if(|_, slot| expired(slot)) {
            tracing::debug!(source = %id, "source closed");
            close(slot.content);
        }
        let mut retry = Vec::new();
        for (id, slot) in &mut self.slots {
            if slot.hidden.is_some() {
                continue;
            }
            if let Content::Failed { retry: at, .. } = slot.content
                && cx.time >= at
            {
                retry.push(id.clone());
                continue;
            }
            slot.poll(id, cx)?;
            let filters = collection
                .source(id)
                .map(|s| s.filters.as_slice())
                .unwrap_or_default();
            slot.output = match &slot.picture {
                Some(picture) => {
                    let enabled = filters.iter().filter(|f| f.enabled).map(|f| &f.kind);
                    Some(slot.effects.apply(cx.gpu, cx.renderer, picture, enabled)?)
                }
                None => None,
            };
        }
        for id in retry {
            let timeline = self.timelines.get(&id).cloned();
            if let Some(slot) = self.slots.get_mut(&id) {
                slot.content = Slot::open(&slot.kind, timeline, None, &self.browser_data, cx);
            }
        }
        Ok(())
    }

    /// True when every visible source of the scene has a picture or will not get one soon.
    pub fn is_ready(&self, scene: &Scene) -> bool {
        scene.items.iter().filter(|i| i.visible).all(|item| {
            self.slots.get(&item.source_id).is_none_or(|slot| {
                slot.picture.is_some() || !matches!(slot.status(), InputStatus::Starting)
            })
        })
    }

    /// The pictures of a scene from back to front.
    pub fn layers(&self, scene: &Scene) -> Vec<Layer> {
        let visible = scene.items.iter().rev().filter(|i| i.visible);
        visible
            .filter_map(|item| {
                let picture = self.slots.get(&item.source_id)?.output.as_ref()?;
                Some(Layer {
                    picture: picture.clone(),
                    placement: item.transform.place(picture.size),
                    filter: item.transform.filter,
                    opacity: 1.0,
                })
            })
            .collect()
    }

    pub fn control_media(&self, id: &SourceId, action: MediaControl) {
        if let Some(Slot {
            content: Content::Open(Input::Media(media)),
            ..
        }) = self.slots.get(id)
        {
            media.control(action);
        }
    }

    /// Opens a source again without waiting for the next attempt.
    pub fn reopen(&mut self, id: &SourceId, cx: &Context<'_>) {
        let timeline = self.timelines.get(id).cloned();
        if let Some(slot) = self.slots.get_mut(id) {
            let error = Error::state("The source is restarting.");
            let old = std::mem::replace(
                &mut slot.content,
                Content::Failed {
                    error,
                    retry: cx.time,
                },
            );
            slot.content = Slot::open(&slot.kind, timeline, Some(old), &self.browser_data, cx);
            slot.problem = None;
        }
    }

    /// Closes everything, because the graphics device changes.
    pub fn close(&mut self) {
        for (_, slot) in self.slots.drain() {
            close(slot.content);
        }
    }

    pub fn uses_display_capture(&self) -> bool {
        let displays = |s: &Slot| matches!(s.kind, SourceKind::Display(_) | SourceKind::Game(_));
        self.slots
            .values()
            .any(|s| s.hidden.is_none() && displays(s))
    }

    pub fn states(&self) -> Vec<SourceState> {
        let mut states: Vec<_> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.hidden.is_none())
            .map(|(id, slot)| SourceState {
                source: id.clone(),
                status: slot.status(),
                size: slot.output.as_ref().map(|p| p.size),
                media: match &slot.content {
                    Content::Open(Input::Media(media)) => Some(media.media_status()),
                    _ => None,
                },
            })
            .collect();
        states.sort_by(|a, b| a.source.cmp(&b.source));
        states
    }
}
