//! Loading and saving of all project files.

use std::fs;
use std::path::{Path, PathBuf};

use recadra_core::{
    CollectionId, Context, Error, ErrorKind, ProfileId, Result, said, set_language,
};
use recadra_scenes::SceneCollection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::atomic;
use crate::document::Format;
use crate::library::Library;
use crate::paths::AppPaths;
use crate::profile::Profile;
use crate::settings::AppSettings;

const SETTINGS: Format = Format {
    name: "recadra/settings",
    former: "rift-studio/settings",
    label: "settings",
    migrations: &[],
};
const PROFILE: Format = Format {
    name: "recadra/profile",
    former: "rift-studio/profile",
    label: "profile",
    migrations: &[],
};
const COLLECTION: Format = Format {
    name: "recadra/scenes",
    former: "rift-studio/scenes",
    label: "scene collection",
    migrations: &[],
};
const LIBRARY: Format = Format {
    name: "recadra/recordings",
    former: "rift-studio/recordings",
    label: "recordings list",
    migrations: &[],
};

/// An entry in a list of profiles or scene collections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NamedEntry {
    pub id: String,
    pub name: String,
}

/// Reads and writes the files below [`AppPaths`].
#[derive(Debug, Clone)]
pub struct ProjectStore {
    paths: AppPaths,
}

/// State restored at startup.
pub struct Restored {
    pub settings: AppSettings,
    pub profile: Profile,
    pub collection: SceneCollection,
    pub library: Library,
    /// Messages about repaired or replaced data, to be shown once.
    pub notes: Vec<String>,
}

/// Ids become file names, and imported files may contain anything.
fn id_file(dir: &Path, id: &str) -> Result<PathBuf> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !valid {
        return Err(Error::invalid("The file contains an invalid id."));
    }
    Ok(dir.join(format!("{id}.json")))
}

/// Settings files use defaults when damaged. Unlike scenes, they can be redone.
fn load_or_default<T: DeserializeOwned + Default>(
    format: &Format,
    path: &Path,
    notes: &mut Vec<String>,
) -> Result<T> {
    match format.load::<T>(path) {
        Ok(Some(loaded)) => {
            notes.extend(loaded.recovered);
            Ok(loaded.value)
        }
        Ok(None) => Ok(T::default()),
        // Starting with defaults would overwrite a file from a newer version.
        Err(e) if e.kind == ErrorKind::Unsupported => Err(e),
        Err(e) => {
            tracing::warn!(error = %e.log_line(), "using defaults");
            let _ = fs::rename(path, path.with_extension("damaged.json"));
            notes.push(format!(
                "The {} file was damaged and has been reset.",
                format.label
            ));
            Ok(T::default())
        }
    }
}

impl ProjectStore {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// Restores the last session, creating a first profile and scene collection
    /// when there are none. From here on, the program speaks the language of the settings.
    pub fn restore(&self) -> Result<Restored> {
        let mut notes = Vec::new();
        let mut settings: AppSettings =
            load_or_default(&SETTINGS, &self.paths.settings_file(), &mut notes)?;
        if let Err(e) = settings.validate() {
            notes.push(format!("Some settings were reset: {e}"));
            settings = AppSettings {
                active_profile: settings.active_profile,
                active_collection: settings.active_collection,
                language: settings.language,
                setup_finished: settings.setup_finished,
                ..Default::default()
            };
        }
        // Before anything new gets a name.
        if let Some(language) = settings.language {
            set_language(language);
        }

        let profiles = self.profiles();
        let wanted = settings.active_profile.as_ref().map(ProfileId::to_string);
        let profile = pick(&profiles, wanted.as_deref())
            .into_iter()
            .find_map(|id| self.load_profile(&ProfileId(id), &mut notes));
        let profile = match profile {
            Some(p) => p,
            None => {
                let p = Profile::new(&free_name(&said("Default"), &profiles));
                self.save_profile(&p)?;
                p
            }
        };

        let collections = self.collections();
        let wanted = settings
            .active_collection
            .as_ref()
            .map(CollectionId::to_string);
        let collection = pick(&collections, wanted.as_deref())
            .into_iter()
            .find_map(|id| self.load_collection(&CollectionId(id), &mut notes));
        let collection = match collection {
            Some(c) => c,
            None => {
                let c = SceneCollection::new(&free_name(&said("Scenes"), &collections));
                self.save_collection(&c)?;
                c
            }
        };

        settings.active_profile = Some(profile.id.clone());
        settings.active_collection = Some(collection.id.clone());
        let library = load_or_default(&LIBRARY, &self.paths.library_file(), &mut notes)?;
        Ok(Restored {
            settings,
            profile,
            collection,
            library,
            notes,
        })
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        settings.validate()?;
        SETTINGS.save(&self.paths.settings_file(), settings)
    }

    pub fn save_library(&self, library: &Library) -> Result<()> {
        LIBRARY.save(&self.paths.library_file(), library)
    }

    // Profiles

    pub fn profiles(&self) -> Vec<NamedEntry> {
        list(&self.paths.profiles_dir())
    }

    /// The ids of all profiles, including those with a damaged file.
    pub fn profile_ids(&self) -> Vec<String> {
        documents(&self.paths.profiles_dir())
            .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
            .collect()
    }

    /// Profiles that were saved last under the former name of the program. Their stream keys
    /// have that name as well.
    pub fn former_profiles(&self) -> Vec<ProfileId> {
        documents(&self.paths.profiles_dir())
            .filter(|p| fs::read(p).is_ok_and(|bytes| PROFILE.is_former(&bytes)))
            .filter_map(|p| Some(ProfileId(p.file_stem()?.to_str()?.to_owned())))
            .collect()
    }

    /// Saves a profile under the present name of the program.
    pub fn renew_profile(&self, id: &ProfileId) -> Result<()> {
        self.save_profile(&self.open_profile(id, &mut Vec::new())?)
    }

    fn load_profile(&self, id: &ProfileId, notes: &mut Vec<String>) -> Option<Profile> {
        self.open_profile(id, notes)
            .inspect_err(|e| notes.push(e.message.clone()))
            .ok()
    }

    pub fn open_profile(&self, id: &ProfileId, notes: &mut Vec<String>) -> Result<Profile> {
        let path = id_file(&self.paths.profiles_dir(), id.as_str())?;
        let loaded = PROFILE
            .load::<Profile>(&path)?
            .ok_or_else(|| Error::not_found("The profile no longer exists."))?;
        notes.extend(loaded.recovered);
        let mut profile = loaded.value;
        if let Err(e) = profile.validate() {
            notes.push(format!("The profile \"{}\" was reset: {e}", profile.name));
            let fresh = if profile.name.trim().is_empty() {
                Profile::new(&said("Profile"))
            } else {
                Profile::new(&profile.name)
            };
            profile = Profile {
                id: profile.id,
                ..fresh
            };
        }
        Ok(profile)
    }

    pub fn save_profile(&self, profile: &Profile) -> Result<()> {
        profile.validate()?;
        let path = id_file(&self.paths.profiles_dir(), profile.id.as_str())?;
        PROFILE.save(&path, profile)
    }

    /// Deletes a profile. A backup stays in the `backups` folder.
    pub fn delete_profile(&self, id: &ProfileId) -> Result<()> {
        delete(&id_file(&self.paths.profiles_dir(), id.as_str())?)
    }

    /// Writes a profile to a file chosen by the user. The stream key is not part
    /// of a profile and is therefore never exported.
    pub fn export_profile(&self, profile: &Profile, target: &Path) -> Result<()> {
        PROFILE.save(target, profile)
    }

    /// Reads an exported profile and stores it under a new id and free name.
    pub fn import_profile(&self, source: &Path) -> Result<Profile> {
        let mut profile: Profile = PROFILE.read(source)?;
        profile.id = ProfileId::new();
        profile.name = free_name(profile.name.trim(), &self.profiles());
        self.save_profile(&profile)?;
        Ok(profile)
    }

    // Scene collections

    pub fn collections(&self) -> Vec<NamedEntry> {
        list(&self.paths.collections_dir())
    }

    fn load_collection(
        &self,
        id: &CollectionId,
        notes: &mut Vec<String>,
    ) -> Option<SceneCollection> {
        self.open_collection(id, notes)
            .inspect_err(|e| notes.push(e.message.clone()))
            .ok()
    }

    pub fn open_collection(
        &self,
        id: &CollectionId,
        notes: &mut Vec<String>,
    ) -> Result<SceneCollection> {
        let path = id_file(&self.paths.collections_dir(), id.as_str())?;
        let loaded = COLLECTION
            .load::<SceneCollection>(&path)?
            .ok_or_else(|| Error::not_found("The scene collection no longer exists."))?;
        notes.extend(loaded.recovered);
        let mut collection = loaded.value;
        notes.extend(collection.repair());
        Ok(collection)
    }

    pub fn save_collection(&self, collection: &SceneCollection) -> Result<()> {
        let path = id_file(&self.paths.collections_dir(), collection.id.as_str())?;
        COLLECTION.save(&path, collection)
    }

    /// Deletes a scene collection. A backup stays in the `backups` folder.
    pub fn delete_collection(&self, id: &CollectionId) -> Result<()> {
        delete(&id_file(&self.paths.collections_dir(), id.as_str())?)
    }

    pub fn export_collection(&self, collection: &SceneCollection, target: &Path) -> Result<()> {
        COLLECTION.save(target, collection)
    }

    pub fn import_collection(
        &self,
        source: &Path,
        notes: &mut Vec<String>,
    ) -> Result<SceneCollection> {
        let mut collection: SceneCollection = COLLECTION.read(source)?;
        notes.extend(collection.repair());
        collection.id = CollectionId::new();
        if collection.name.trim().is_empty() {
            collection.name = said("Scenes");
        }
        collection.name = free_name(collection.name.trim(), &self.collections());
        self.save_collection(&collection)?;
        Ok(collection)
    }
}

/// Ids to try, starting with the preferred one.
fn pick(entries: &[NamedEntry], preferred: Option<&str>) -> Vec<String> {
    let mut ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
    if let Some(pos) = ids.iter().position(|id| Some(id.as_str()) == preferred) {
        ids.swap(0, pos);
    }
    ids
}

/// Returns `base` or a numbered variant that no entry uses yet.
pub fn free_name(base: &str, entries: &[NamedEntry]) -> String {
    let taken = |name: &str| entries.iter().any(|e| e.name.eq_ignore_ascii_case(name));
    if !taken(base) {
        return base.to_owned();
    }
    // "Default 2" continues with "Default 3" instead of "Default 2 2".
    let stem = match base.rsplit_once(' ') {
        Some((stem, n)) if !stem.is_empty() && n.parse::<u32>().is_ok() => stem,
        _ => base,
    };
    (2u32..)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

fn delete(path: &Path) -> Result<()> {
    let content = fs::read(path).context("The file no longer exists.")?;
    atomic::back_up(path, &content)?;
    fs::remove_file(path).context("The file could not be deleted.")
}

fn documents(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
}

/// Lists documents by name. Unreadable files are skipped here and reported when
/// they are opened.
fn list(dir: &Path) -> Vec<NamedEntry> {
    #[derive(Deserialize)]
    struct Envelope {
        data: NamedEntry,
    }
    let mut entries: Vec<NamedEntry> = documents(dir)
        .filter_map(|p| {
            let entry = serde_json::from_slice::<Envelope>(&fs::read(&p).ok()?)
                .ok()?
                .data;
            // The id inside must match the file name, or opening it would fail.
            (p.file_stem()?.to_str()? == entry.id).then_some(entry)
        })
        .collect();
    entries.sort_by_key(|e| e.name.to_lowercase());
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use recadra_scenes::{SourceKind, SourceTypeId, Transform};

    fn store() -> (tempfile::TempDir, ProjectStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(AppPaths::in_folder(dir.path()));
        (dir, store)
    }

    #[test]
    fn first_start_creates_a_usable_project() {
        let (_dir, store) = store();
        let first = store.restore().unwrap();
        assert!(first.notes.is_empty(), "{:?}", first.notes);
        assert_eq!(first.collection.scenes.len(), 1);
        store.save_settings(&first.settings).unwrap();
        // A second start finds the same data instead of creating more.
        let second = store.restore().unwrap();
        assert_eq!(second.profile, first.profile);
        assert_eq!(second.collection, first.collection);
        assert_eq!((store.profiles().len(), store.collections().len()), (1, 1));
    }

    #[test]
    fn changes_survive_a_restart() {
        let (_dir, store) = store();
        let mut state = store.restore().unwrap();
        let scene = state.collection.current_scene.clone();
        let text = SourceKind::default_for(SourceTypeId::Text);
        state
            .collection
            .add_source(&scene, "Title", text, Transform::default())
            .unwrap();
        state.profile.recording.audio_kbps = 256;
        state.settings.snap_distance = 25;
        store.save_collection(&state.collection).unwrap();
        store.save_profile(&state.profile).unwrap();
        store.save_settings(&state.settings).unwrap();

        let again = store.restore().unwrap();
        assert_eq!(again.collection, state.collection);
        assert_eq!(again.profile, state.profile);
        assert_eq!(again.settings, state.settings);
    }

    #[test]
    fn damaged_files_do_not_prevent_a_start() {
        let (_dir, store) = store();
        let state = store.restore().unwrap();
        store.save_settings(&state.settings).unwrap();
        fs::write(store.paths().settings_file(), "{{{").unwrap();
        let path = id_file(
            &store.paths().collections_dir(),
            state.collection.id.as_str(),
        )
        .unwrap();
        fs::write(&path, "").unwrap();
        let again = store.restore().unwrap();
        assert!(!again.notes.is_empty());
        assert_eq!(again.collection.scenes.len(), 1);
    }

    #[test]
    fn export_and_import_create_an_independent_copy() {
        let (dir, store) = store();
        let state = store.restore().unwrap();
        let file = dir.path().join("export.json");
        store.export_collection(&state.collection, &file).unwrap();
        let copy = store.import_collection(&file, &mut Vec::new()).unwrap();
        assert_ne!(copy.id, state.collection.id);
        assert_eq!(copy.name, "Scenes 2");
        assert_eq!(copy.scenes, state.collection.scenes);
        // A profile is not a scene collection.
        assert!(store.import_profile(&file).is_err());
    }

    #[test]
    fn exported_profiles_contain_no_stream_key_field() {
        let (dir, store) = store();
        let state = store.restore().unwrap();
        let file = dir.path().join("profile.json");
        store.export_profile(&state.profile, &file).unwrap();
        let text = fs::read_to_string(&file).unwrap().to_lowercase();
        assert!(!text.contains("\"key\"") && !text.contains("stream_key"));
    }

    #[test]
    fn ids_cannot_point_outside_the_folder() {
        for bad in ["", "..", r"..\x", "a/b", "C:x", &"a".repeat(65)] {
            assert!(id_file(Path::new("d"), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn deleting_keeps_a_backup() {
        let (_dir, store) = store();
        let state = store.restore().unwrap();
        let path = id_file(&store.paths().profiles_dir(), state.profile.id.as_str()).unwrap();
        store.delete_profile(&state.profile.id).unwrap();
        assert!(!path.exists());
        assert_eq!(atomic::backups(&path).len(), 1);
        assert!(store.profiles().is_empty());
    }
}
