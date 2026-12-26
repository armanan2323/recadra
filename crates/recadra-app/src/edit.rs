//! Changes to scenes and sources.

use recadra_core::{FilterId, ItemId, Result, SceneId, Size, SourceId, Vec2};
use recadra_scenes::{
    Align, AudioSettings, DuplicateMode, FilterKind, MoveTo, SceneCollection, SourceKind,
    Transform, TransitionSettings,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One change that can be undone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum Edit {
    AddScene {
        name: String,
    },
    RenameScene {
        scene: SceneId,
        name: String,
    },
    DuplicateScene {
        scene: SceneId,
        mode: DuplicateMode,
    },
    MoveScene {
        scene: SceneId,
        to: MoveTo,
    },
    RemoveScene {
        scene: SceneId,
    },
    /// Without a transform the source gets a sensible place on the canvas.
    AddSource {
        scene: SceneId,
        name: String,
        kind: SourceKind,
        #[serde(default)]
        #[ts(optional)]
        transform: Option<Transform>,
    },
    /// Shows a source of another scene as well.
    PlaceSource {
        scene: SceneId,
        source: SourceId,
    },
    RemoveItem {
        scene: SceneId,
        item: ItemId,
    },
    MoveItem {
        scene: SceneId,
        item: ItemId,
        to: MoveTo,
    },
    DuplicateItem {
        scene: SceneId,
        item: ItemId,
        mode: DuplicateMode,
    },
    SetTransform {
        scene: SceneId,
        item: ItemId,
        transform: Transform,
    },
    SetVisible {
        scene: SceneId,
        item: ItemId,
        visible: bool,
    },
    SetLocked {
        scene: SceneId,
        item: ItemId,
        locked: bool,
    },
    RenameSource {
        source: SourceId,
        name: String,
    },
    UpdateSource {
        source: SourceId,
        kind: SourceKind,
    },
    SetAudio {
        source: SourceId,
        audio: AudioSettings,
    },
    AddGlobalAudio {
        name: String,
        kind: SourceKind,
    },
    RemoveGlobalAudio {
        source: SourceId,
    },
    AddFilter {
        source: SourceId,
        kind: FilterKind,
    },
    UpdateFilter {
        source: SourceId,
        filter: FilterId,
        kind: FilterKind,
    },
    SetFilterEnabled {
        source: SourceId,
        filter: FilterId,
        enabled: bool,
    },
    RenameFilter {
        source: SourceId,
        filter: FilterId,
        name: String,
    },
    MoveFilter {
        source: SourceId,
        filter: FilterId,
        to: MoveTo,
    },
    RemoveFilter {
        source: SourceId,
        filter: FilterId,
    },
    SetTransition {
        transition: TransitionSettings,
    },
}

/// Ids of what an edit created.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Edited {
    pub scene: Option<SceneId>,
    pub source: Option<SourceId>,
    pub item: Option<ItemId>,
    pub filter: Option<FilterId>,
}

/// Photos are often larger than the canvas. Only the beginning of the file is read.
fn fits(path: &str, canvas: Size) -> bool {
    image::image_dimensions(path).is_ok_and(|(w, h)| w <= canvas.width && h <= canvas.height)
}

/// Where a new source appears.
fn first_place(kind: &SourceKind, canvas: Size) -> Transform {
    let mut transform = Transform::default();
    match kind {
        SourceKind::Color(_) => transform.stretch_to_canvas(canvas),
        SourceKind::Image(image) if !fits(&image.path, canvas) => transform.fit_to_canvas(canvas),
        SourceKind::Browser(page)
            if page.size.width > canvas.width || page.size.height > canvas.height =>
        {
            transform.fit_to_canvas(canvas);
        }
        // Their size is up to the user, so they appear in the middle at full size.
        SourceKind::Text(_) | SourceKind::Image(_) | SourceKind::Browser(_) => {
            transform.align = Align::Center;
            transform.position = Vec2::new(canvas.width as f32 / 2.0, canvas.height as f32 / 2.0);
        }
        _ => transform.fit_to_canvas(canvas),
    }
    transform
}

impl Edit {
    /// Edits with the same key that follow each other quickly are undone together, for
    /// example while a slider is moved.
    pub(crate) fn merge_key(&self) -> Option<String> {
        Some(match self {
            Self::SetTransform { item, .. } => format!("transform {item}"),
            Self::UpdateSource { source, .. } => format!("source {source}"),
            Self::SetAudio { source, .. } => format!("audio {source}"),
            Self::UpdateFilter { filter, .. } => format!("filter {filter}"),
            Self::SetTransition { .. } => "transition".into(),
            _ => return None,
        })
    }

    pub(crate) fn apply(self, c: &mut SceneCollection, canvas: Size) -> Result<Edited> {
        let mut new = Edited::default();
        match self {
            Self::AddScene { name } => new.scene = Some(c.add_scene(&name)?),
            Self::RenameScene { scene, name } => c.rename_scene(&scene, &name)?,
            Self::DuplicateScene { scene, mode } => {
                new.scene = Some(c.duplicate_scene(&scene, mode)?);
            }
            Self::MoveScene { scene, to } => c.move_scene(&scene, to)?,
            Self::RemoveScene { scene } => c.remove_scene(&scene)?,
            Self::AddSource {
                scene,
                name,
                kind,
                transform,
            } => {
                let transform = transform.unwrap_or_else(|| first_place(&kind, canvas));
                let (source, item) = c.add_source(&scene, &name, kind, transform)?;
                (new.source, new.item) = (Some(source), Some(item));
            }
            Self::PlaceSource { scene, source } => {
                let transform = first_place(&c.source(&source)?.kind, canvas);
                new.item = Some(c.place_source(&scene, &source, transform)?);
            }
            Self::RemoveItem { scene, item } => c.remove_item(&scene, &item)?,
            Self::MoveItem { scene, item, to } => c.move_item(&scene, &item, to)?,
            Self::DuplicateItem { scene, item, mode } => {
                let copy = c.duplicate_item(&scene, &item, mode)?;
                new.source = Some(c.item(&scene, &copy)?.source_id.clone());
                new.item = Some(copy);
            }
            Self::SetTransform {
                scene,
                item,
                transform,
            } => {
                c.set_transform(&scene, &item, transform)?;
            }
            Self::SetVisible {
                scene,
                item,
                visible,
            } => {
                c.item_mut(&scene, &item)?.visible = visible;
            }
            Self::SetLocked {
                scene,
                item,
                locked,
            } => c.item_mut(&scene, &item)?.locked = locked,
            Self::RenameSource { source, name } => c.rename_source(&source, &name)?,
            Self::UpdateSource { source, kind } => c.update_source(&source, kind)?,
            Self::SetAudio { source, audio } => c.update_audio(&source, audio)?,
            Self::AddGlobalAudio { name, kind } => {
                new.source = Some(c.add_global_audio(&name, kind)?);
            }
            Self::RemoveGlobalAudio { source } => c.remove_global_audio(&source)?,
            Self::AddFilter { source, kind } => new.filter = Some(c.add_filter(&source, kind)?),
            Self::UpdateFilter {
                source,
                filter,
                kind,
            } => {
                c.update_filter(&source, &filter, kind)?;
            }
            Self::SetFilterEnabled {
                source,
                filter,
                enabled,
            } => {
                c.set_filter_enabled(&source, &filter, enabled)?;
            }
            Self::RenameFilter {
                source,
                filter,
                name,
            } => {
                c.rename_filter(&source, &filter, &name)?;
            }
            Self::MoveFilter { source, filter, to } => c.move_filter(&source, &filter, to)?,
            Self::RemoveFilter { source, filter } => c.remove_filter(&source, &filter)?,
            Self::SetTransition { transition } => {
                transition.validate()?;
                c.transition = transition;
            }
        }
        Ok(new)
    }
}
