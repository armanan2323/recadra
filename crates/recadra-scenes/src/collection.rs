//! Scene collections and the operations that edit them.

use std::collections::HashSet;

use recadra_core::{
    CollectionId, Error, ErrorKind, FilterId, ItemId, Result, Rgba, SceneId, SourceId, said,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::filter::{Filter, FilterKind, FilterTarget};
use crate::source::{AudioSettings, Source, SourceKind};
use crate::transform::Transform;

const MAX_NAME_CHARS: usize = 120;

/// One placement of a source in a scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SceneItem {
    pub id: ItemId,
    pub source_id: SourceId,
    pub visible: bool,
    /// Locked items cannot be moved or resized in the preview.
    pub locked: bool,
    #[serde(default)]
    pub transform: Transform,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Scene {
    pub id: SceneId,
    pub name: String,
    /// Front to back: the first item covers the ones after it.
    pub items: Vec<SceneItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TransitionKind {
    Cut,
    #[default]
    Fade,
    /// Fades out to a color, then into the next scene.
    FadeToColor,
    SlideLeft,
    SlideRight,
    WipeLeft,
    WipeRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct TransitionSettings {
    pub kind: TransitionKind,
    pub duration_ms: u32,
    /// Used by "fade to color".
    pub color: Rgba,
}

impl Default for TransitionSettings {
    fn default() -> Self {
        Self {
            kind: TransitionKind::Fade,
            duration_ms: 300,
            color: Rgba::BLACK,
        }
    }
}

impl TransitionSettings {
    pub fn validate(&self) -> Result<()> {
        if self.kind != TransitionKind::Cut && !(50..=20_000).contains(&self.duration_ms) {
            return Err(Error::invalid(
                "A transition must last between 50 ms and 20 seconds.",
            ));
        }
        Ok(())
    }
}

/// How a scene or item is duplicated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DuplicateMode {
    /// The copy uses the same source. Changes to it apply to both.
    Reference,
    /// The copy gets its own source with the same settings.
    Copy,
}

/// Target position in an ordered list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MoveTo {
    Up,
    Down,
    Top,
    Bottom,
    Index(u32),
}

/// All scenes and sources of one setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SceneCollection {
    pub id: CollectionId,
    pub name: String,
    pub scenes: Vec<Scene>,
    pub sources: Vec<Source>,
    pub current_scene: SceneId,
    /// Audio sources that are active in every scene.
    #[serde(default)]
    pub global_audio: Vec<SourceId>,
    #[serde(default)]
    pub transition: TransitionSettings,
}

/// Trims a name and checks its length.
fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid("Enter a name."));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::invalid(format!(
            "Use at most {MAX_NAME_CHARS} characters."
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(Error::invalid(
            "The name contains characters that cannot be displayed.",
        ));
    }
    Ok(name.to_owned())
}

/// Returns `base`, or `base 2`, `base 3` and so on if it is taken.
fn unique_name<'a>(base: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: HashSet<String> = taken.map(str::to_lowercase).collect();
    if !taken.contains(&base.to_lowercase()) {
        return base.to_owned();
    }
    // "Camera 2" continues with "Camera 3" instead of "Camera 2 2".
    let stem = match base.rsplit_once(' ') {
        Some((stem, n)) if !stem.is_empty() && n.parse::<u32>().is_ok() => stem,
        _ => base,
    };
    (2u32..)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_else(|| base.to_owned())
}

fn reorder<T>(list: &mut Vec<T>, from: usize, to: MoveTo) {
    let last = list.len() - 1;
    let target = match to {
        MoveTo::Up => from.saturating_sub(1),
        MoveTo::Down => (from + 1).min(last),
        MoveTo::Top => 0,
        MoveTo::Bottom => last,
        MoveTo::Index(i) => (i as usize).min(last),
    };
    let entry = list.remove(from);
    list.insert(target, entry);
}

impl SceneCollection {
    /// A collection with one empty scene.
    pub fn new(name: &str) -> Self {
        let scene = Scene {
            id: SceneId::new(),
            name: said("Scene"),
            items: Vec::new(),
        };
        Self {
            id: CollectionId::new(),
            name: name.to_owned(),
            current_scene: scene.id.clone(),
            scenes: vec![scene],
            sources: Vec::new(),
            global_audio: Vec::new(),
            transition: TransitionSettings::default(),
        }
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        self.name = clean_name(name)?;
        Ok(())
    }

    // Lookup

    pub fn scene(&self, id: &SceneId) -> Result<&Scene> {
        self.scenes
            .iter()
            .find(|s| s.id == *id)
            .ok_or_else(scene_missing)
    }

    fn scene_mut(&mut self, id: &SceneId) -> Result<&mut Scene> {
        self.scenes
            .iter_mut()
            .find(|s| s.id == *id)
            .ok_or_else(scene_missing)
    }

    pub fn source(&self, id: &SourceId) -> Result<&Source> {
        self.sources
            .iter()
            .find(|s| s.id == *id)
            .ok_or_else(source_missing)
    }

    pub fn source_mut(&mut self, id: &SourceId) -> Result<&mut Source> {
        self.sources
            .iter_mut()
            .find(|s| s.id == *id)
            .ok_or_else(source_missing)
    }

    pub fn item(&self, scene: &SceneId, item: &ItemId) -> Result<&SceneItem> {
        self.scene(scene)?
            .items
            .iter()
            .find(|i| i.id == *item)
            .ok_or_else(item_missing)
    }

    /// Mutable access to an item. Callers validate what they write.
    pub fn item_mut(&mut self, scene: &SceneId, item: &ItemId) -> Result<&mut SceneItem> {
        self.scene_mut(scene)?
            .items
            .iter_mut()
            .find(|i| i.id == *item)
            .ok_or_else(item_missing)
    }

    pub fn current(&self) -> Result<&Scene> {
        self.scene(&self.current_scene)
    }

    /// Names of the scenes that show a source.
    pub fn scenes_using(&self, source: &SourceId) -> Vec<&str> {
        self.scenes
            .iter()
            .filter(|s| s.items.iter().any(|i| i.source_id == *source))
            .map(|s| s.name.as_str())
            .collect()
    }

    /// Sources that must run while `scene` is shown: its items plus global audio.
    pub fn active_sources(&self, scene: &SceneId) -> Vec<SourceId> {
        let mut seen = HashSet::new();
        let items = self
            .scene(scene)
            .map(|s| s.items.as_slice())
            .unwrap_or_default();
        items
            .iter()
            .filter(|i| i.visible)
            .map(|i| &i.source_id)
            .chain(&self.global_audio)
            .filter(|id| seen.insert((*id).clone()))
            .cloned()
            .collect()
    }

    // Scenes

    pub fn add_scene(&mut self, name: &str) -> Result<SceneId> {
        let name = unique_name(
            &clean_name(name)?,
            self.scenes.iter().map(|s| s.name.as_str()),
        );
        let id = SceneId::new();
        self.scenes.push(Scene {
            id: id.clone(),
            name,
            items: Vec::new(),
        });
        Ok(id)
    }

    pub fn rename_scene(&mut self, id: &SceneId, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        let lower = name.to_lowercase();
        if self
            .scenes
            .iter()
            .any(|s| s.id != *id && s.name.to_lowercase() == lower)
        {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                format!("There is already a scene named \"{name}\"."),
            ));
        }
        self.scene_mut(id)?.name = name;
        Ok(())
    }

    pub fn duplicate_scene(&mut self, id: &SceneId, mode: DuplicateMode) -> Result<SceneId> {
        let original = self.scene(id)?.clone();
        let index = self
            .scenes
            .iter()
            .position(|s| s.id == *id)
            .ok_or_else(scene_missing)?;
        let name = unique_name(&original.name, self.scenes.iter().map(|s| s.name.as_str()));
        let mut items = original.items;
        // A source used twice in the scene stays shared inside the copy.
        let mut copies: Vec<(SourceId, SourceId)> = Vec::new();
        for item in &mut items {
            item.id = ItemId::new();
            if mode == DuplicateMode::Copy {
                let copy = match copies.iter().find(|(from, _)| *from == item.source_id) {
                    Some((_, to)) => to.clone(),
                    None => {
                        let to = self.copy_source(&item.source_id)?;
                        copies.push((item.source_id.clone(), to.clone()));
                        to
                    }
                };
                item.source_id = copy;
            }
        }
        let new_id = SceneId::new();
        self.scenes.insert(
            index + 1,
            Scene {
                id: new_id.clone(),
                name,
                items,
            },
        );
        Ok(new_id)
    }

    pub fn move_scene(&mut self, id: &SceneId, to: MoveTo) -> Result<()> {
        let index = self
            .scenes
            .iter()
            .position(|s| s.id == *id)
            .ok_or_else(scene_missing)?;
        reorder(&mut self.scenes, index, to);
        Ok(())
    }

    /// Removes a scene and every source that no other scene uses.
    pub fn remove_scene(&mut self, id: &SceneId) -> Result<()> {
        let index = self
            .scenes
            .iter()
            .position(|s| s.id == *id)
            .ok_or_else(scene_missing)?;
        if self.scenes.len() == 1 {
            return Err(Error::state("A scene collection needs at least one scene."));
        }
        self.scenes.remove(index);
        if self.current_scene == *id {
            self.current_scene = self.scenes[index.min(self.scenes.len() - 1)].id.clone();
        }
        self.drop_unused_sources();
        Ok(())
    }

    pub fn set_current_scene(&mut self, id: &SceneId) -> Result<()> {
        self.scene(id)?;
        self.current_scene = id.clone();
        Ok(())
    }

    // Sources and items

    fn new_source(&mut self, name: &str, kind: SourceKind) -> Result<SourceId> {
        kind.validate()?;
        let name = unique_name(
            &clean_name(name)?,
            self.sources.iter().map(|s| s.name.as_str()),
        );
        let id = SourceId::new();
        self.sources.push(Source {
            id: id.clone(),
            name,
            kind,
            audio: AudioSettings::default(),
            filters: Vec::new(),
        });
        Ok(id)
    }

    fn copy_source(&mut self, id: &SourceId) -> Result<SourceId> {
        let mut copy = self.source(id)?.clone();
        copy.id = SourceId::new();
        copy.name = unique_name(&copy.name, self.sources.iter().map(|s| s.name.as_str()));
        for filter in &mut copy.filters {
            filter.id = FilterId::new();
        }
        let new_id = copy.id.clone();
        self.sources.push(copy);
        Ok(new_id)
    }

    /// Creates a source and places it in front of the scene.
    pub fn add_source(
        &mut self,
        scene: &SceneId,
        name: &str,
        kind: SourceKind,
        transform: Transform,
    ) -> Result<(SourceId, ItemId)> {
        self.scene(scene)?;
        transform.validate()?;
        let source = self.new_source(name, kind)?;
        let item = self.place_source(scene, &source, transform)?;
        Ok((source, item))
    }

    /// Places an existing source in a scene.
    pub fn place_source(
        &mut self,
        scene: &SceneId,
        source: &SourceId,
        transform: Transform,
    ) -> Result<ItemId> {
        self.source(source)?;
        transform.validate()?;
        let id = ItemId::new();
        let item = SceneItem {
            id: id.clone(),
            source_id: source.clone(),
            visible: true,
            locked: false,
            transform,
        };
        self.scene_mut(scene)?.items.insert(0, item);
        Ok(id)
    }

    /// Adds an audio source that is active in every scene.
    pub fn add_global_audio(&mut self, name: &str, kind: SourceKind) -> Result<SourceId> {
        if kind.has_video() || !kind.has_audio() {
            return Err(Error::invalid(
                "Only audio devices can be active in every scene.",
            ));
        }
        let id = self.new_source(name, kind)?;
        self.global_audio.push(id.clone());
        Ok(id)
    }

    pub fn remove_global_audio(&mut self, id: &SourceId) -> Result<()> {
        if !self.global_audio.contains(id) {
            return Err(source_missing());
        }
        self.global_audio.retain(|s| s != id);
        self.drop_unused_sources();
        Ok(())
    }

    /// Removes an item, and its source if nothing else uses it.
    pub fn remove_item(&mut self, scene: &SceneId, item: &ItemId) -> Result<()> {
        self.item(scene, item)?;
        self.scene_mut(scene)?.items.retain(|i| i.id != *item);
        self.drop_unused_sources();
        Ok(())
    }

    pub fn move_item(&mut self, scene: &SceneId, item: &ItemId, to: MoveTo) -> Result<()> {
        let items = &mut self.scene_mut(scene)?.items;
        let index = items
            .iter()
            .position(|i| i.id == *item)
            .ok_or_else(item_missing)?;
        reorder(items, index, to);
        Ok(())
    }

    /// Duplicates an item directly in front of the original.
    pub fn duplicate_item(
        &mut self,
        scene: &SceneId,
        item: &ItemId,
        mode: DuplicateMode,
    ) -> Result<ItemId> {
        let mut copy = self.item(scene, item)?.clone();
        if mode == DuplicateMode::Copy {
            copy.source_id = self.copy_source(&copy.source_id)?;
        }
        copy.id = ItemId::new();
        copy.locked = false;
        let id = copy.id.clone();
        let items = &mut self.scene_mut(scene)?.items;
        let index = items
            .iter()
            .position(|i| i.id == *item)
            .ok_or_else(item_missing)?;
        items.insert(index, copy);
        Ok(id)
    }

    pub fn set_transform(
        &mut self,
        scene: &SceneId,
        item: &ItemId,
        transform: Transform,
    ) -> Result<()> {
        transform.validate()?;
        let entry = self.item_mut(scene, item)?;
        if entry.locked {
            return Err(Error::state(
                "The source is locked. Unlock it to move or resize it.",
            ));
        }
        entry.transform = transform;
        Ok(())
    }

    pub fn rename_source(&mut self, id: &SourceId, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        let lower = name.to_lowercase();
        if self
            .sources
            .iter()
            .any(|s| s.id != *id && s.name.to_lowercase() == lower)
        {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                format!("There is already a source named \"{name}\"."),
            ));
        }
        self.source_mut(id)?.name = name;
        Ok(())
    }

    /// Replaces the settings of a source. The type cannot change.
    pub fn update_source(&mut self, id: &SourceId, kind: SourceKind) -> Result<()> {
        kind.validate()?;
        let source = self.source_mut(id)?;
        if source.kind.type_id() != kind.type_id() {
            return Err(Error::invalid("A source cannot change its type."));
        }
        source.kind = kind;
        Ok(())
    }

    pub fn update_audio(&mut self, id: &SourceId, audio: AudioSettings) -> Result<()> {
        audio.validate()?;
        let source = self.source_mut(id)?;
        if !source.kind.has_audio() {
            return Err(Error::invalid("This source has no sound."));
        }
        source.audio = audio;
        Ok(())
    }

    fn drop_unused_sources(&mut self) {
        let used: HashSet<SourceId> = self
            .scenes
            .iter()
            .flat_map(|s| s.items.iter().map(|i| i.source_id.clone()))
            .chain(self.global_audio.iter().cloned())
            .collect();
        self.sources.retain(|s| used.contains(&s.id));
    }

    // Filters

    pub fn add_filter(&mut self, id: &SourceId, kind: FilterKind) -> Result<FilterId> {
        kind.validate()?;
        let source = self.source_mut(id)?;
        let fits = match kind.target() {
            FilterTarget::Video => source.kind.has_video(),
            FilterTarget::Audio => source.kind.has_audio(),
        };
        if !fits {
            return Err(Error::invalid(
                "This filter does not work with this type of source.",
            ));
        }
        if source.filters.len() >= 32 {
            return Err(Error::invalid("A source can have at most 32 filters."));
        }
        let name = unique_name(
            &said(kind.default_name()),
            source.filters.iter().map(|f| f.name.as_str()),
        );
        let filter = Filter {
            id: FilterId::new(),
            name,
            enabled: true,
            kind,
        };
        let filter_id = filter.id.clone();
        source.filters.push(filter);
        Ok(filter_id)
    }

    fn filter_mut(&mut self, source: &SourceId, filter: &FilterId) -> Result<&mut Filter> {
        self.source_mut(source)?
            .filters
            .iter_mut()
            .find(|f| f.id == *filter)
            .ok_or_else(filter_missing)
    }

    pub fn update_filter(
        &mut self,
        source: &SourceId,
        filter: &FilterId,
        kind: FilterKind,
    ) -> Result<()> {
        kind.validate()?;
        let entry = self.filter_mut(source, filter)?;
        if !entry.kind.same_type(&kind) {
            return Err(Error::invalid("A filter cannot change its type."));
        }
        entry.kind = kind;
        Ok(())
    }

    pub fn set_filter_enabled(
        &mut self,
        source: &SourceId,
        filter: &FilterId,
        enabled: bool,
    ) -> Result<()> {
        self.filter_mut(source, filter)?.enabled = enabled;
        Ok(())
    }

    pub fn rename_filter(
        &mut self,
        source: &SourceId,
        filter: &FilterId,
        name: &str,
    ) -> Result<()> {
        let name = clean_name(name)?;
        self.filter_mut(source, filter)?.name = name;
        Ok(())
    }

    pub fn move_filter(&mut self, source: &SourceId, filter: &FilterId, to: MoveTo) -> Result<()> {
        let filters = &mut self.source_mut(source)?.filters;
        let index = filters
            .iter()
            .position(|f| f.id == *filter)
            .ok_or_else(filter_missing)?;
        reorder(filters, index, to);
        Ok(())
    }

    pub fn remove_filter(&mut self, source: &SourceId, filter: &FilterId) -> Result<()> {
        self.filter_mut(source, filter)?;
        self.source_mut(source)?.filters.retain(|f| f.id != *filter);
        Ok(())
    }

    // Loading

    /// Repairs data that was edited by hand or damaged, so that the rest of the
    /// application can rely on the invariants. Returns what was changed.
    pub fn repair(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        let mut seen = HashSet::new();
        self.sources.retain(|s| {
            let keep = seen.insert(s.id.clone());
            if !keep {
                notes.push(format!(
                    "Removed a second source with the id of \"{}\".",
                    s.name
                ));
            }
            keep
        });
        for source in &mut self.sources {
            if source.kind.validate().is_err() {
                notes.push(format!("Reset invalid settings of \"{}\".", source.name));
                source.kind = SourceKind::default_for(source.kind.type_id());
            }
            if source.audio.validate().is_err() {
                notes.push(format!(
                    "Reset invalid audio settings of \"{}\".",
                    source.name
                ));
                source.audio = AudioSettings::default();
            }
            let before = source.filters.len();
            source.filters.retain(|f| f.kind.validate().is_ok());
            if source.filters.len() != before {
                notes.push(format!("Removed invalid filters from \"{}\".", source.name));
            }
        }
        let known: HashSet<SourceId> = self.sources.iter().map(|s| s.id.clone()).collect();
        let mut item_ids = HashSet::new();
        for scene in &mut self.scenes {
            let before = scene.items.len();
            scene
                .items
                .retain(|i| known.contains(&i.source_id) && item_ids.insert(i.id.clone()));
            if scene.items.len() != before {
                notes.push(format!(
                    "Removed entries without a source from \"{}\".",
                    scene.name
                ));
            }
            for item in &mut scene.items {
                if item.transform.validate().is_err() {
                    notes.push(format!("Reset an invalid position in \"{}\".", scene.name));
                    item.transform = Transform::default();
                }
            }
        }
        self.global_audio.retain(|id| known.contains(id));
        if self.scenes.is_empty() {
            notes.push("Added a scene because the collection had none.".into());
            self.scenes.push(Scene {
                id: SceneId::new(),
                name: said("Scene"),
                items: Vec::new(),
            });
        }
        if self.scene(&self.current_scene).is_err() {
            self.current_scene = self.scenes[0].id.clone();
        }
        if self.transition.validate().is_err() {
            notes.push("Reset the transition settings.".into());
            self.transition = TransitionSettings::default();
        }
        self.drop_unused_sources();
        notes
    }
}

fn scene_missing() -> Error {
    Error::not_found("The scene no longer exists.")
}
fn source_missing() -> Error {
    Error::not_found("The source no longer exists.")
}
fn item_missing() -> Error {
    Error::not_found("The source is no longer part of this scene.")
}
fn filter_missing() -> Error {
    Error::not_found("The filter no longer exists.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{ChromaKey, Gain};
    use crate::source::{ColorSettings, SourceTypeId, TextSettings};
    use proptest::prelude::*;

    fn color() -> SourceKind {
        SourceKind::Color(ColorSettings::default())
    }

    fn mic() -> SourceKind {
        SourceKind::default_for(SourceTypeId::AudioInput)
    }

    fn with_items(names: &[&str]) -> (SceneCollection, SceneId, Vec<ItemId>) {
        let mut c = SceneCollection::new("Test");
        let scene = c.current_scene.clone();
        let items = names
            .iter()
            .map(|n| {
                c.add_source(&scene, n, color(), Transform::default())
                    .unwrap()
                    .1
            })
            .collect();
        (c, scene, items)
    }

    fn order(c: &SceneCollection, scene: &SceneId) -> Vec<String> {
        c.scene(scene)
            .unwrap()
            .items
            .iter()
            .map(|i| c.source(&i.source_id).unwrap().name.clone())
            .collect()
    }

    #[test]
    fn new_items_go_to_the_front() {
        let (c, scene, _) = with_items(&["back", "middle", "front"]);
        assert_eq!(order(&c, &scene), ["front", "middle", "back"]);
    }

    #[test]
    fn items_can_be_reordered() {
        let (mut c, scene, items) = with_items(&["a", "b", "c"]); // shown as c b a
        c.move_item(&scene, &items[0], MoveTo::Top).unwrap();
        assert_eq!(order(&c, &scene), ["a", "c", "b"]);
        c.move_item(&scene, &items[0], MoveTo::Down).unwrap();
        assert_eq!(order(&c, &scene), ["c", "a", "b"]);
        c.move_item(&scene, &items[2], MoveTo::Index(99)).unwrap();
        assert_eq!(order(&c, &scene), ["a", "b", "c"]);
    }

    #[test]
    fn names_stay_unique() {
        let (c, scene, _) = with_items(&["Camera", "Camera", "camera 2"]);
        assert_eq!(order(&c, &scene), ["camera 3", "Camera 2", "Camera"]);
        let mut c = SceneCollection::new("Test");
        let id = c.add_scene("Scene").unwrap();
        assert_eq!(c.scene(&id).unwrap().name, "Scene 2");
        let err = c.rename_scene(&id, " scene ").unwrap_err();
        assert_eq!(err.kind, ErrorKind::AlreadyExists);
    }

    #[test]
    fn bad_names_are_rejected() {
        let mut c = SceneCollection::new("Test");
        assert!(c.add_scene("   ").is_err());
        assert!(c.add_scene("a\nb").is_err());
        assert!(c.add_scene(&"x".repeat(500)).is_err());
    }

    #[test]
    fn the_last_scene_cannot_be_removed() {
        let mut c = SceneCollection::new("Test");
        let first = c.current_scene.clone();
        assert!(c.remove_scene(&first).is_err());
        let second = c.add_scene("Other").unwrap();
        c.remove_scene(&first).unwrap();
        assert_eq!(c.current_scene, second);
    }

    #[test]
    fn shared_sources_live_until_the_last_use_is_gone() {
        let (mut c, first, items) = with_items(&["Shared"]);
        let source = c.item(&first, &items[0]).unwrap().source_id.clone();
        let second = c.add_scene("Second").unwrap();
        let other = c
            .place_source(&second, &source, Transform::default())
            .unwrap();
        assert_eq!(c.scenes_using(&source).len(), 2);
        c.remove_item(&first, &items[0]).unwrap();
        assert!(c.source(&source).is_ok());
        c.remove_item(&second, &other).unwrap();
        assert!(c.source(&source).is_err());
    }

    #[test]
    fn duplicate_scene_as_reference_or_copy() {
        let (mut c, scene, _) = with_items(&["A", "B"]);
        let by_ref = c.duplicate_scene(&scene, DuplicateMode::Reference).unwrap();
        assert_eq!(c.sources.len(), 2);
        assert_eq!(order(&c, &by_ref), ["B", "A"]);
        let copy = c.duplicate_scene(&scene, DuplicateMode::Copy).unwrap();
        assert_eq!(c.sources.len(), 4);
        assert_eq!(order(&c, &copy), ["B 2", "A 2"]);
        // Item ids must be unique, or editing one scene would affect the other.
        let ids: HashSet<_> = c
            .scenes
            .iter()
            .flat_map(|s| s.items.iter().map(|i| &i.id))
            .collect();
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn locked_items_do_not_move() {
        let (mut c, scene, items) = with_items(&["A"]);
        c.item_mut(&scene, &items[0]).unwrap().locked = true;
        let err = c
            .set_transform(&scene, &items[0], Transform::default())
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidState);
    }

    #[test]
    fn source_type_and_filter_type_are_fixed() {
        let (mut c, scene, items) = with_items(&["A"]);
        let source = c.item(&scene, &items[0]).unwrap().source_id.clone();
        assert!(
            c.update_source(&source, SourceKind::Text(TextSettings::default()))
                .is_err()
        );
        let filter = c
            .add_filter(&source, FilterKind::ChromaKey(ChromaKey::default()))
            .unwrap();
        assert!(
            c.update_filter(&source, &filter, FilterKind::Gain(Gain::default()))
                .is_err()
        );
    }

    #[test]
    fn filters_must_match_the_kind_of_signal() {
        let (mut c, scene, items) = with_items(&["A"]);
        let picture = c.item(&scene, &items[0]).unwrap().source_id.clone();
        assert!(
            c.add_filter(&picture, FilterKind::Gain(Gain::default()))
                .is_err()
        );
        let voice = c.add_global_audio("Mic", mic()).unwrap();
        assert!(
            c.add_filter(&voice, FilterKind::Gain(Gain::default()))
                .is_ok()
        );
        assert!(
            c.add_filter(&voice, FilterKind::ChromaKey(ChromaKey::default()))
                .is_err()
        );
    }

    #[test]
    fn global_audio_is_active_everywhere_and_hidden_items_are_not() {
        let (mut c, scene, items) = with_items(&["A"]);
        let voice = c.add_global_audio("Mic", mic()).unwrap();
        assert!(c.add_global_audio("Bad", color()).is_err());
        let other = c.add_scene("Other").unwrap();
        assert_eq!(c.active_sources(&other), vec![voice.clone()]);
        assert_eq!(c.active_sources(&scene).len(), 2);
        c.item_mut(&scene, &items[0]).unwrap().visible = false;
        assert_eq!(c.active_sources(&scene), vec![voice]);
    }

    #[test]
    fn repair_restores_invariants() {
        let (mut c, _, _) = with_items(&["A", "B"]);
        c.sources.remove(0); // leaves a dangling item
        c.sources[0].audio.volume_db = f32::INFINITY;
        c.scenes[0].items[0].transform.rotation = f32::NAN;
        c.current_scene = SceneId::from("gone");
        c.transition.duration_ms = 0;
        let notes = c.repair();
        assert_eq!(notes.len(), 4, "{notes:?}");
        assert_eq!(c.scenes[0].items.len(), 1);
        assert!(c.current().is_ok());
        assert!(c.repair().is_empty(), "a second pass must find nothing");

        c.scenes.clear();
        c.repair();
        assert_eq!(c.scenes.len(), 1);
    }

    #[test]
    fn collections_survive_json() {
        let (mut c, _, _) = with_items(&["A", "B"]);
        c.add_global_audio("Mic", mic()).unwrap();
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<SceneCollection>(&json).unwrap(), c);
    }

    #[derive(Debug, Clone)]
    enum Op {
        AddScene,
        RemoveScene(usize),
        DuplicateScene(usize, bool),
        AddSource(usize),
        RemoveItem(usize, usize),
        DuplicateItem(usize, usize, bool),
        MoveItem(usize, usize, u32),
        MoveScene(usize, u32),
    }

    fn any_op() -> impl Strategy<Value = Op> {
        prop_oneof![
            Just(Op::AddScene),
            any::<usize>().prop_map(Op::RemoveScene),
            (any::<usize>(), any::<bool>()).prop_map(|(a, b)| Op::DuplicateScene(a, b)),
            any::<usize>().prop_map(Op::AddSource),
            (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Op::RemoveItem(a, b)),
            (any::<usize>(), any::<usize>(), any::<bool>())
                .prop_map(|(a, b, c)| Op::DuplicateItem(a, b, c)),
            (any::<usize>(), any::<usize>(), 0u32..10).prop_map(|(a, b, c)| Op::MoveItem(a, b, c)),
            (any::<usize>(), 0u32..10).prop_map(|(a, b)| Op::MoveScene(a, b)),
        ]
    }

    proptest! {
        /// Whatever sequence of edits is made, `repair` never finds a problem.
        #[test]
        fn edits_never_break_invariants(ops in prop::collection::vec(any_op(), 0..40)) {
            let mut c = SceneCollection::new("Test");
            let mode = |b| if b { DuplicateMode::Copy } else { DuplicateMode::Reference };
            for op in ops {
                if c.scenes.len() > 12 { break; }
                let scene_at = |c: &SceneCollection, i: usize| c.scenes[i % c.scenes.len()].clone();
                match op {
                    Op::AddScene => { c.add_scene("Scene").unwrap(); }
                    Op::RemoveScene(i) => { let s = scene_at(&c, i); let _ = c.remove_scene(&s.id); }
                    Op::DuplicateScene(i, b) => { let s = scene_at(&c, i); c.duplicate_scene(&s.id, mode(b)).unwrap(); }
                    Op::AddSource(i) => { let s = scene_at(&c, i); c.add_source(&s.id, "Source", color(), Transform::default()).unwrap(); }
                    Op::RemoveItem(i, j) => { let s = scene_at(&c, i); if !s.items.is_empty() { c.remove_item(&s.id, &s.items[j % s.items.len()].id).unwrap(); } }
                    Op::DuplicateItem(i, j, b) => { let s = scene_at(&c, i); if !s.items.is_empty() { c.duplicate_item(&s.id, &s.items[j % s.items.len()].id, mode(b)).unwrap(); } }
                    Op::MoveItem(i, j, to) => { let s = scene_at(&c, i); if !s.items.is_empty() { c.move_item(&s.id, &s.items[j % s.items.len()].id, MoveTo::Index(to)).unwrap(); } }
                    Op::MoveScene(i, to) => { let s = scene_at(&c, i); c.move_scene(&s.id, MoveTo::Index(to)).unwrap(); }
                }
                let sources_before = c.sources.len();
                prop_assert!(c.repair().is_empty());
                prop_assert_eq!(c.sources.len(), sources_before, "unused sources were left behind");
                let names: HashSet<_> = c.sources.iter().map(|s| s.name.to_lowercase()).collect();
                prop_assert_eq!(names.len(), c.sources.len());
            }
        }
    }
}
