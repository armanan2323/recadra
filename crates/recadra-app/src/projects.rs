//! Profiles and scene collections.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use recadra_core::{
    CollectionId, Error, ErrorKind, Language, ProfileId, Result, said, set_language,
};
use recadra_project::store::free_name;
use recadra_project::{AppPaths, NamedEntry, Profile, ProjectStore, StreamServer};
use recadra_scenes::SceneCollection;
use recadra_streaming::{SecretStore, ServerAddress, key_name};

use crate::event::*;
use crate::studio::{Events, FileFilter, State, Studio};

const JSON: &[&str] = &["json"];
const PROFILE_FILE: FileFilter = FileFilter {
    name: "Recadra profile",
    extensions: JSON,
};
const SCENES_FILE: FileFilter = FileFilter {
    name: "Recadra scenes",
    extensions: JSON,
};

/// Deletes the stream keys of all profiles. The uninstaller asks for this together with the
/// data folders, because Windows keeps the keys in another place.
pub fn delete_stream_keys(paths: &AppPaths, secrets: &dyn SecretStore) -> Result<()> {
    let profiles = ProjectStore::new(paths.clone()).profile_ids();
    let deleted = profiles.iter().map(|id| delete_keys(id, secrets));
    // One that cannot be deleted must not prevent the others.
    deleted.fold(Ok(()), Result::and)
}

/// Deletes the stream keys of a profile, as many as possible.
fn delete_keys(profile: &str, secrets: &dyn SecretStore) -> Result<()> {
    StreamServer::ALL
        .map(|server| secrets.delete(&key_name(profile, server)))
        .into_iter()
        .collect()
}

/// Finds out for which servers of a profile a stream key is stored.
pub(crate) fn saved_keys(
    profile: &ProfileId,
    secrets: &dyn SecretStore,
    events: &Events,
) -> Vec<StreamServer> {
    let find = |server| secrets.read(&key_name(profile.as_str(), server));
    // It takes a moment to be sure that there is none, so both are looked for together.
    let (first, second) = std::thread::scope(|scope| {
        let second = scope.spawn(|| find(StreamServer::Second));
        let lost = |_| Err(Error::internal("The thread that looks for a key stopped."));
        (
            find(StreamServer::First),
            second.join().unwrap_or_else(lost),
        )
    });
    [(StreamServer::First, first), (StreamServer::Second, second)]
        .into_iter()
        .filter_map(|(server, key)| match key {
            Ok(key) => key.map(|_| server),
            Err(e) => {
                events.error(&e);
                None
            }
        })
        .collect()
}

/// Everything that has got a name at the first start, with that name in the current language.
fn first_names<'a>(
    profile: &'a mut Profile,
    collection: &'a mut SceneCollection,
) -> Vec<(&'a mut String, String)> {
    let mut names = vec![
        (&mut profile.name, said("Default")),
        (&mut collection.name, said("Scenes")),
    ];
    let scene = collection.scenes.first_mut();
    names.extend(scene.map(|scene| (&mut scene.name, said("Scene"))));
    let tracks = profile.audio.track_names.iter_mut().zip(1..);
    names.extend(tracks.map(|(name, n)| (name, said(&format!("Track {n}")))));
    names
}

/// Trims a name and checks that no other entry uses it.
fn check_name(name: &str, entries: &[NamedEntry], own_id: Option<&str>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(Error::invalid("Enter a name of up to 120 characters."));
    }
    let taken =
        |e: &&NamedEntry| Some(e.id.as_str()) != own_id && e.name.eq_ignore_ascii_case(name);
    if let Some(other) = entries.iter().find(taken) {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            format!("The name \"{}\" is already used.", other.name),
        ));
    }
    Ok(name.to_owned())
}

impl Studio {
    /// Saves before other data takes the place of the current one.
    fn save_current(&self) -> Result<()> {
        self.save();
        if self.save_failed.load(Ordering::Acquire) {
            return Err(Error::new(
                ErrorKind::Io,
                "The current changes could not be saved, so nothing else was opened.",
            ));
        }
        Ok(())
    }

    fn show_notes(&self, notes: Vec<String>) {
        notes
            .into_iter()
            .for_each(|note| self.events.tell(NoticeLevel::Warning, note));
    }

    /// Changes the language during the setup. The first names were given before anybody could
    /// choose it, so they follow, unless somebody has changed them.
    pub(crate) fn set_first_language(&self, state: &mut State, language: Language) {
        let mut collection = (*state.collection).clone();
        let unchanged: Vec<bool> = first_names(&mut state.profile, &mut collection)
            .into_iter()
            .map(|(name, first)| *name == first)
            .collect();
        set_language(language);
        let names = first_names(&mut state.profile, &mut collection);
        for ((name, first), unchanged) in names.into_iter().zip(unchanged) {
            if unchanged {
                *name = first;
            }
        }
        state.touch(|u| u.profile = true);
        self.events.send(Change::Profile(state.profile_state()));
        self.replace_collection(state, collection);
    }

    /// The lists of names are read from the files.
    pub(crate) fn update_lists(&self) {
        self.save();
        self.events.send(Change::Profiles(self.store.profiles()));
        self.events
            .send(Change::Collections(self.store.collections()));
    }

    fn exported(&self, path: std::path::PathBuf) {
        let message = format!("Exported as {}.", crate::shell::file_name(&path));
        let action = Some(NoticeAction::RevealFile {
            file: self.remember_file(path),
        });
        self.events.notice(Notice {
            level: NoticeLevel::Success,
            message,
            detail: None,
            action,
        });
    }

    // Profiles

    /// Applies the video and audio settings of a profile, or none of them.
    fn apply_profile(&self, state: &State, profile: &Profile) -> Result<()> {
        self.engine.set_video(&profile.video)?;
        self.engine.set_audio(&profile.audio).inspect_err(|_| {
            let _ = self.engine.set_video(&state.profile.video);
        })
    }

    /// Changes the settings of the current profile.
    pub fn set_profile(&self, mut profile: Profile) -> Result<()> {
        profile.validate()?;
        let renamed = {
            let mut state = self.state.lock();
            if profile.id != state.profile.id {
                return Err(Error::state("Another profile is active now."));
            }
            // Only a new address, so that an imported profile with a wrong one can be changed.
            let (new, old) = (&profile.streaming, &state.profile.streaming);
            for (new, old) in [
                (&new.server, &old.server),
                (&new.second.server, &old.second.server),
            ] {
                if new != old && !new.trim().is_empty() {
                    ServerAddress::parse(new)?;
                }
            }
            let renamed = profile.name != state.profile.name;
            if renamed {
                let own = Some(profile.id.as_str());
                profile.name = check_name(&profile.name, &self.store.profiles(), own)?;
            }
            self.apply_profile(&state, &profile)?;
            self.replay.set_length(profile.recording.replay_seconds);
            state.profile = profile;
            state.touch(|u| u.profile = true);
            self.events.send(Change::Profile(state.profile_state()));
            renamed
        };
        if renamed {
            self.save();
            self.events.send(Change::Profiles(self.store.profiles()));
        }
        Ok(())
    }

    fn require_no_outputs(&self) -> Result<()> {
        if self.engine.is_busy() {
            return Err(Error::state(
                "Stop recording, streaming and the replay before switching profiles.",
            ));
        }
        Ok(())
    }

    pub fn open_profile(&self, profile: ProfileId) -> Result<()> {
        if self.state.lock().profile.id == profile {
            return Ok(());
        }
        self.require_no_outputs()?;
        self.save_current()?;
        let mut notes = Vec::new();
        let profile = self.store.open_profile(&profile, &mut notes)?;
        let keys_saved = saved_keys(&profile.id, self.secrets.as_ref(), &self.events);
        {
            let mut state = self.state.lock();
            self.apply_profile(&state, &profile)?;
            state.settings.active_profile = Some(profile.id.clone());
            state.profile = profile;
            state.keys_saved = keys_saved;
            state.touch(|u| u.settings = true);
            self.events.send(Change::Profile(state.profile_state()));
        }
        self.show_notes(notes);
        Ok(())
    }

    fn add_profile(&self, profile: Profile) -> Result<()> {
        self.require_no_outputs()?;
        self.store.save_profile(&profile)?;
        self.events.send(Change::Profiles(self.store.profiles()));
        self.open_profile(profile.id)
    }

    /// Creates a profile with default settings and switches to it.
    pub fn new_profile(&self, name: String) -> Result<()> {
        self.add_profile(Profile::new(&check_name(
            &name,
            &self.store.profiles(),
            None,
        )?))
    }

    /// Copies the current profile and switches to the copy. Stream keys are not copied.
    pub fn duplicate_profile(&self, name: String) -> Result<()> {
        let name = check_name(&name, &self.store.profiles(), None)?;
        let current = self.state.lock().profile.clone();
        self.add_profile(Profile {
            id: ProfileId::new(),
            name,
            ..current
        })
    }

    /// Deletes a profile and its stream keys.
    pub fn delete_profile(&self, profile: ProfileId) -> Result<()> {
        let others = self
            .store
            .profiles()
            .into_iter()
            .find(|e| e.id != profile.as_str());
        let Some(other) = others else {
            return Err(Error::state("The last profile cannot be deleted."));
        };
        if self.state.lock().profile.id == profile {
            self.open_profile(ProfileId(other.id))?;
        }
        self.store.delete_profile(&profile)?;
        if let Err(e) = delete_keys(profile.as_str(), self.secrets.as_ref()) {
            self.events.error(&e);
        }
        self.events.send(Change::Profiles(self.store.profiles()));
        Ok(())
    }

    /// Asks for a file and writes the current profile to it, without the stream keys.
    pub fn export_profile(&self) -> Result<()> {
        let profile = self.state.lock().profile.clone();
        let name = format!(
            "{}.json",
            recadra_project::filename::sanitize(&profile.name)
        );
        if let Some(path) = self.host.save_file("Export profile", &name, PROFILE_FILE) {
            self.store.export_profile(&profile, &path)?;
            self.exported(path);
        }
        Ok(())
    }

    /// Asks for a file and adds its profile to the list.
    pub fn import_profile(&self) -> Result<Option<NamedEntry>> {
        let Some(path) = self.host.open_file("Import profile", PROFILE_FILE) else {
            return Ok(None);
        };
        let profile = self.store.import_profile(&path)?;
        self.events.send(Change::Profiles(self.store.profiles()));
        Ok(Some(NamedEntry {
            id: profile.id.0,
            name: profile.name,
        }))
    }

    // Scene collections

    fn show_collection(&self, collection: SceneCollection) {
        let mut state = self.state.lock();
        state.settings.active_collection = Some(collection.id.clone());
        state.collection = Arc::new(collection);
        state.history.clear();
        state.touch(|u| u.settings = true);
        self.engine.set_collection(state.collection.clone());
        self.events.send(Change::Scenes(state.scene_state()));
    }

    pub fn open_collection(&self, collection: CollectionId) -> Result<()> {
        if self.state.lock().collection.id == collection {
            return Ok(());
        }
        self.save_current()?;
        let mut notes = Vec::new();
        self.show_collection(self.store.open_collection(&collection, &mut notes)?);
        self.show_notes(notes);
        Ok(())
    }

    fn add_collection(&self, collection: SceneCollection) -> Result<()> {
        self.save_current()?;
        self.store.save_collection(&collection)?;
        self.events
            .send(Change::Collections(self.store.collections()));
        self.show_collection(collection);
        Ok(())
    }

    /// Creates an empty scene collection and switches to it.
    pub fn new_collection(&self, name: String) -> Result<()> {
        let name = check_name(&name, &self.store.collections(), None)?;
        self.add_collection(SceneCollection::new(&name))
    }

    /// Copies the current scene collection and switches to the copy.
    pub fn duplicate_collection(&self, name: String) -> Result<()> {
        let name = check_name(&name, &self.store.collections(), None)?;
        let current = (*self.state.lock().collection).clone();
        self.add_collection(SceneCollection {
            id: CollectionId::new(),
            name,
            ..current
        })
    }

    pub fn rename_collection(&self, name: String) -> Result<()> {
        {
            let mut state = self.state.lock();
            let mut collection = (*state.collection).clone();
            let own = Some(collection.id.as_str());
            let name = check_name(&name, &self.store.collections(), own)?;
            collection.rename(&name)?;
            self.replace_collection(&mut state, collection);
        }
        self.save();
        self.events
            .send(Change::Collections(self.store.collections()));
        Ok(())
    }

    pub fn delete_collection(&self, collection: CollectionId) -> Result<()> {
        let others = self
            .store
            .collections()
            .into_iter()
            .find(|e| e.id != collection.as_str());
        let Some(other) = others else {
            return Err(Error::state("The last scene collection cannot be deleted."));
        };
        if self.state.lock().collection.id == collection {
            self.open_collection(CollectionId(other.id))?;
        }
        self.store.delete_collection(&collection)?;
        self.events
            .send(Change::Collections(self.store.collections()));
        Ok(())
    }

    /// Asks for a file and writes the current scenes to it.
    pub fn export_collection(&self) -> Result<()> {
        let collection = self.state.lock().collection.clone();
        let name = format!(
            "{}.json",
            recadra_project::filename::sanitize(&collection.name)
        );
        if let Some(path) = self
            .host
            .save_file("Export scene collection", &name, SCENES_FILE)
        {
            self.store.export_collection(&collection, &path)?;
            self.exported(path);
        }
        Ok(())
    }

    /// Asks for a file and adds its scenes to the list.
    pub fn import_collection(&self) -> Result<Option<NamedEntry>> {
        let Some(path) = self.host.open_file("Import scene collection", SCENES_FILE) else {
            return Ok(None);
        };
        let mut notes = Vec::new();
        let collection = self.store.import_collection(&path, &mut notes)?;
        self.show_notes(notes);
        self.events
            .send(Change::Collections(self.store.collections()));
        Ok(Some(NamedEntry {
            id: collection.id.0,
            name: collection.name,
        }))
    }

    /// A name for a new profile or collection that is not used yet.
    pub fn suggest_name(&self, base: String, collection: bool) -> Result<String> {
        let entries = if collection {
            self.store.collections()
        } else {
            self.store.profiles()
        };
        Ok(free_name(base.trim(), &entries))
    }
}
