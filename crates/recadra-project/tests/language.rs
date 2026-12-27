//! The language applies to the whole process, so this test has a program of its own.

use std::fs;

use recadra_core::{Language, set_language};
use recadra_project::settings::AppSettings;
use recadra_project::{AppPaths, ProjectStore};

#[test]
fn first_names_are_in_the_chosen_language() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProjectStore::new(AppPaths::in_folder(dir.path()));
    // Windows speaks another language than the user has chosen.
    set_language(Language::En);
    let settings = AppSettings {
        language: Some(Language::Ru),
        ..Default::default()
    };
    store.save_settings(&settings).unwrap();

    let first = store.restore().unwrap();
    assert_eq!(first.profile.name, "Основной");
    assert_eq!(first.collection.name, "Сцены");
    assert_eq!(first.collection.scenes[0].name, "Сцена");

    // It stays when other settings have to be reset.
    store.save_settings(&first.settings).unwrap();
    let file = store.paths().settings_file();
    let text = fs::read_to_string(&file).unwrap();
    let damaged = text.replace("\"snap_distance\": 10", "\"snap_distance\": 9999");
    assert_ne!(damaged, text);
    fs::write(&file, damaged).unwrap();
    let again = store.restore().unwrap();
    assert_eq!(again.notes.len(), 1, "{:?}", again.notes);
    assert_eq!(again.settings, first.settings);
}
