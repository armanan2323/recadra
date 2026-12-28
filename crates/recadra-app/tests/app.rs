//! Uses the application the way its window does, through commands and events.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use recadra_app::*;
use recadra_core::{Error, ErrorKind, Language, ProfileId, RecordingId, Result};
use recadra_encoding::{EncoderInfo, EncoderState};
use recadra_project::AppPaths;
use recadra_streaming::SecretStore;
use serde_json::{Value, json};

#[derive(Default)]
struct Window {
    events: Mutex<Vec<AppEvent>>,
    /// Answers of the user to the next dialogs.
    answers: Mutex<VecDeque<Option<PathBuf>>>,
    closed: Mutex<bool>,
    activities: Mutex<Vec<Activity>>,
    signals: Mutex<Vec<Signal>>,
}

impl Window {
    fn answer(&self) -> Option<PathBuf> {
        self.answers
            .lock()
            .pop_front()
            .expect("an unexpected dialog")
    }
}

impl Host for Window {
    fn event(&self, event: AppEvent) {
        self.events.lock().push(event);
    }
    fn activity(&self, activity: Activity) {
        self.activities.lock().push(activity);
    }
    fn signal(&self, signal: Signal) {
        self.signals.lock().push(signal);
    }
    fn open_file(&self, _: &str, _: FileFilter) -> Option<PathBuf> {
        self.answer()
    }
    fn save_file(&self, _: &str, name: &str, _: FileFilter) -> Option<PathBuf> {
        self.answer().map(|folder| folder.join(name))
    }
    fn open_folder(&self, _: &str) -> Option<PathBuf> {
        self.answer()
    }
    fn quit(&self) {
        *self.closed.lock() = true;
    }
}

/// Keys by name, and whether writing fails.
#[derive(Default, Clone)]
struct Secrets(Arc<Mutex<HashMap<String, String>>>, Arc<Mutex<bool>>);

impl SecretStore for Secrets {
    fn read(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.lock().get(name).cloned())
    }
    fn write(&self, name: &str, secret: &str) -> Result<()> {
        if *self.1.lock() {
            return Err(Error::new(ErrorKind::Io, "Windows refused the key."));
        }
        self.0.lock().insert(name.into(), secret.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.0.lock().remove(name);
        Ok(())
    }
}

struct App {
    folder: PathBuf,
    window: Arc<Window>,
    secrets: Secrets,
    studio: Arc<Studio>,
    _dir: Option<tempfile::TempDir>,
}

fn start(folder: &Path, secrets: Secrets) -> App {
    let only_openh264 = |info: &EncoderInfo| match info.id {
        "libopenh264" => EncoderState::Available { fps: 300 },
        _ => EncoderState::NotIncluded,
    };
    start_with(folder, secrets, Arc::new(only_openh264), true)
}

fn start_with(folder: &Path, secrets: Secrets, probe: Arc<Probe>, software: bool) -> App {
    let paths = AppPaths::in_folder(&folder.join("data"));
    start_in(paths, folder, secrets, probe, software)
}

fn start_in(
    paths: AppPaths,
    folder: &Path,
    secrets: Secrets,
    probe: Arc<Probe>,
    software: bool,
) -> App {
    let window = Arc::new(Window::default());
    let log = recadra_diagnostics::init(&paths.logs_dir()).unwrap();
    let studio = Studio::start(Options {
        paths,
        log,
        host: window.clone(),
        secrets: Box::new(secrets.clone()),
        probe,
        system_language: Language::En,
        software,
    })
    .unwrap();
    App {
        folder: folder.to_owned(),
        window,
        secrets,
        studio,
        _dir: None,
    }
}

fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), Secrets::default());
    app._dir = Some(dir);
    // Small pictures keep the test fast without a graphics card.
    let mut profile = app.get("snapshot", json!({}))["profile"]["profile"].clone();
    let size = json!({"width": 640, "height": 360});
    (profile["video"]["base"], profile["video"]["output"]) = (size.clone(), size);
    profile["video"]["fps"] = json!({"num": 30, "den": 1});
    profile["recording"]["directory"] = json!(app.folder.join("videos"));
    app.get("set_profile", json!({"profile": profile}));
    app
}

impl App {
    fn call(&self, command: &str, arguments: Value) -> Result<Value> {
        call(&self.studio, command, arguments)
    }

    fn get(&self, command: &str, arguments: Value) -> Value {
        self.call(command, arguments)
            .unwrap_or_else(|e| panic!("{command}: {}", e.log_line()))
    }

    fn snapshot(&self) -> Value {
        self.get("snapshot", json!({}))
    }

    fn collection(&self) -> Value {
        self.snapshot()["scenes"]["collection"].clone()
    }

    fn edit(&self, edit: Value) -> Value {
        self.get("edit", json!({"edit": edit}))
    }

    fn scene(&self) -> String {
        self.collection()["current_scene"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn add_color(&self) -> Value {
        let settings = json!({
            "color": "#c82828ff",
            "size": {"width": 640, "height": 360}
        });
        self.edit(json!({
            "type": "add_source", "scene": self.scene(), "name": "Background",
            "kind": {"type": "color", "settings": settings}
        }))
    }

    fn notices(&self) -> Vec<Notice> {
        let events = self.window.events.lock();
        let notice = |e: &AppEvent| match &e.change {
            Change::Notice(notice) => Some(notice.clone()),
            _ => None,
        };
        events.iter().filter_map(notice).collect()
    }

    /// Clips and conversions let every other program go first, so they can take long.
    fn wait(&self, what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(90),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn phase(&self, what: &str) -> String {
        self.get("status", json!({}))[what]["phase"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Waits until the recording is that long. On a busy computer, it begins later.
    fn recorded(&self, ms: u64) {
        self.wait("the pictures of the recording", || {
            let output = self.get("status", json!({}))["recorder"]["recording"]["output"].clone();
            output["duration_ms"].as_u64() >= Some(ms)
        });
    }

    fn record(&self, ms: u64) {
        self.get("start_recording", json!({}));
        self.recorded(ms);
        self.get("stop_recording", json!({}));
        self.wait("the end of the recording", || {
            self.phase("recorder") == "idle"
        });
    }
}

fn probe(path: &str) -> recadra_ffmpeg::MediaInfo {
    recadra_ffmpeg::probe(Path::new(path)).unwrap()
}

#[test]
fn a_recording_is_made_converted_and_listed() {
    let app = app();
    app.add_color();
    let mut profile = app.snapshot()["profile"]["profile"].clone();
    profile["recording"]["remux_to_mp4"] = json!(true);
    app.get("set_profile", json!({"profile": profile}));

    app.get("start_recording", json!({}));
    let again = app.call("start_recording", json!({})).unwrap_err();
    assert_eq!(again.kind, ErrorKind::InvalidState);
    app.wait("the taskbar", || {
        app.window.activities.lock().last()
            == Some(&Activity {
                recording: true,
                ..Default::default()
            })
    });
    // The canvas cannot change under a running recording.
    profile["video"]["fps"] = json!({"num": 60, "den": 1});
    assert_eq!(
        app.call("set_profile", json!({"profile": profile}))
            .unwrap_err()
            .kind,
        ErrorKind::InvalidState
    );
    assert_eq!(
        app.snapshot()["profile"]["profile"]["video"]["fps"]["num"],
        30
    );
    app.recorded(700);
    app.get("pause_recording", json!({"paused": true}));
    app.wait("the pause", || app.phase("recorder") == "paused");
    app.get("pause_recording", json!({"paused": false}));
    let entries = app.snapshot()["library"]["entries"].clone();
    assert_eq!(entries[0]["state"], "recording");
    // The running file is protected.
    let id = entries[0]["id"].clone();
    assert!(
        app.call("forget_recording", json!({"recording": id}))
            .is_err()
    );
    assert!(
        app.call("convert_recording", json!({"recording": id}))
            .is_err()
    );
    app.recorded(1200);
    app.get("stop_recording", json!({}));

    app.wait("the conversion", || {
        app.snapshot()["library"]["entries"]
            .as_array()
            .unwrap()
            .len()
            == 2
    });
    let entries = app.snapshot()["library"]["entries"].clone();
    for (entry, extension) in [(&entries[0], ".mp4"), (&entries[1], ".mkv")] {
        let path = entry["path"].as_str().unwrap();
        assert!(
            path.ends_with(extension) && entry["state"] == "complete",
            "{entry}"
        );
        let info = probe(path);
        assert!(info.duration_ms > 900, "{info:?}");
        assert!(entry["size_bytes"].as_u64().unwrap() > 1000);
    }
    app.wait("the message", || {
        app.notices()
            .iter()
            .any(|n| n.level == NoticeLevel::Success && n.message.contains(".mp4"))
    });

    // Files that disappear are found, and removing an entry keeps its file.
    std::fs::remove_file(entries[0]["path"].as_str().unwrap()).unwrap();
    assert_eq!(
        app.get("missing_recordings", json!({})),
        json!([entries[0]["id"]])
    );
    assert!(
        app.call("reveal_recording", json!({"recording": entries[0]["id"]}))
            .is_err()
    );
    app.get("forget_recording", json!({"recording": entries[1]["id"]}));
    assert!(Path::new(entries[1]["path"].as_str().unwrap()).exists());
    // It would be part of the recorded sound, so nobody hears it without asking for it.
    assert_eq!(*app.window.signals.lock(), []);
}

#[test]
fn a_replay_is_saved_with_a_key() {
    let app = app();
    app.add_color();
    let perform = |action: &str| app.get("perform", json!({"action": {"type": action}}));
    let told = |text: &str| app.notices().iter().any(|n| n.message.contains(text));
    let signals = || std::mem::take(&mut *app.window.signals.lock());
    let entries = || app.snapshot()["library"]["entries"].clone();
    // Nothing is kept before the user wants it, and the key explains why.
    assert_eq!(app.phase("replay"), "off");
    perform("save_replay");
    app.wait("the explanation", || told("The replay is off"));
    assert_eq!(entries(), json!([]));

    perform("toggle_replay");
    app.wait("the replay", || app.phase("replay") == "on");
    app.wait("the taskbar", || {
        app.window.activities.lock().last()
            == Some(&Activity {
                replay: true,
                ..Default::default()
            })
    });
    let error = app.call("new_profile", json!({"name": "Other"}));
    assert_eq!(error.unwrap_err().kind, ErrorKind::InvalidState);
    let length = || {
        let status = app.get("status", json!({}));
        status["replay"]["length_ms"].as_u64().unwrap()
    };
    app.wait("a second", || length() > 1000);
    perform("save_replay");
    app.wait("the file", || told("Replay saved as Replay 2"));
    let entry = entries()[0].clone();
    assert_eq!(entry["state"], "complete", "{entry}");
    let path = entry["path"].as_str().unwrap();
    assert!(path.contains(r"\videos\Replay 2"), "{path}");
    assert!(probe(path).duration_ms > 900);
    app.wait("the signals", || app.window.signals.lock().len() == 3);
    assert_eq!(signals(), [Signal::Failed, Signal::On, Signal::Saved]);

    // Another length applies at once. The copy is made as for recordings.
    app.wait("three seconds", || length() > 3000);
    let mut profile = app.snapshot()["profile"]["profile"].clone();
    profile["recording"]["remux_to_mp4"] = json!(true);
    profile["recording"]["replay_seconds"] = json!(4);
    let refused = app.call("set_profile", json!({"profile": profile}));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::InvalidInput);
    profile["recording"]["replay_seconds"] = json!(5);
    app.get("set_profile", json!({"profile": profile}));
    app.get("save_replay", json!({}));
    app.wait("the copy", || told("Converted to Replay 2"));
    assert_eq!(entries().as_array().unwrap().len(), 3);

    // It does not keep the window open. What was not saved is gone.
    assert!(app.studio.may_close());
    perform("toggle_replay");
    app.wait("the end", || app.phase("replay") == "off");
    app.wait("the signals", || app.window.signals.lock().len() == 2);
    assert_eq!(signals(), [Signal::Saved, Signal::Off]);

    // Every kind of sound has a switch of its own.
    let mut settings = app.snapshot()["settings"].clone();
    (settings["replay_sounds"], settings["output_sounds"]) = (json!(false), json!(true));
    app.get("set_settings", json!({"settings": settings}));
    app.get("start_replay", json!({}));
    app.record(400);
    app.wait("the signals", || app.window.signals.lock().len() == 2);
    assert_eq!(signals(), [Signal::On, Signal::Off]);

    // Whoever saves something right before the end finds it in the list.
    app.wait("another second", || length() > 1000);
    std::thread::scope(|scope| {
        let studio = &app.studio;
        scope.spawn(move || call(studio, "save_replay", json!({})).unwrap());
        app.wait("the beginning", || {
            app.get("status", json!({}))["replay"]["saving"] == true || told("Replay saved")
        });
        app.get("quit", json!({}));
    });
    assert_eq!(app.phase("replay"), "off");
    assert_eq!(signals(), [], "nobody has to hear that the program ends");
    let count = entries().as_array().unwrap().len();
    let next = start(&app.folder, Secrets::default());
    let after = next.snapshot()["library"]["entries"].clone();
    assert_eq!(after.as_array().unwrap().len(), count);
    assert_eq!(next.phase("replay"), "off", "it never starts on its own");
}

#[test]
fn everything_is_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = start(dir.path(), Secrets::default());
    let id = first.add_color()["source"].clone();
    first.edit(json!({"type": "rename_source", "source": id, "name": "Red"}));
    first.edit(json!({"type": "add_scene", "name": "Second"}));
    let mut settings = first.snapshot()["settings"].clone();
    settings["theme"] = json!("light");
    settings["snap_distance"] = json!(25);
    // This is not a setting that the window may change.
    settings["enabled_plugins"] = json!(["com.example.evil"]);
    first.get("set_settings", json!({"settings": settings}));
    first.get(
        "set_stream_key",
        json!({"server": "first", "key": "abc-123"}),
    );
    first.get("quit", json!({}));
    assert!(*first.window.closed.lock());
    let secrets = first.secrets.clone();
    drop(first);

    let second = start(dir.path(), secrets);
    let snapshot = second.snapshot();
    assert_eq!(
        snapshot["scenes"]["collection"]["sources"][0]["name"],
        "Red"
    );
    assert_eq!(
        snapshot["scenes"]["collection"]["scenes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(snapshot["settings"]["theme"], "light");
    assert_eq!(snapshot["settings"]["snap_distance"], 25);
    assert_eq!(snapshot["settings"]["enabled_plugins"], json!([]));
    assert_eq!(snapshot["profile"]["stream_keys_saved"], json!(["first"]));
    // The key is neither in what the window gets nor in any file.
    assert!(!snapshot.to_string().contains("abc-123"));
    second.studio.shutdown();
    let mut folders = vec![dir.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else {
                let content = std::fs::read(entry.path()).unwrap();
                assert!(
                    !String::from_utf8_lossy(&content).contains("abc-123"),
                    "{entry:?}"
                );
            }
        }
    }
}

#[test]
fn a_crash_leaves_a_repairable_recording() {
    let app = app();
    app.add_color();
    app.record(800);
    let entry = app.snapshot()["library"]["entries"][0].clone();
    let path = PathBuf::from(entry["path"].as_str().unwrap());
    let folder = app.folder.clone();
    app.studio.shutdown();
    // The state after a crash: the file is cut off and the list says it is being written.
    let content = std::fs::read(&path).unwrap();
    std::fs::write(&path, &content[..content.len() * 3 / 4]).unwrap();
    let list = AppPaths::in_folder(&folder.join("data")).library_file();
    let text = std::fs::read_to_string(&list).unwrap();
    assert!(text.contains("\"complete\""));
    std::fs::write(&list, text.replace("\"complete\"", "\"recording\"")).unwrap();

    let next = start(&folder, Secrets::default());
    let snapshot = next.snapshot();
    let notice = &snapshot["notices"][0];
    assert!(
        notice["message"].as_str().unwrap().contains("interrupted"),
        "{notice}"
    );
    assert_eq!(notice["action"]["type"], "repair_recording");
    assert_eq!(snapshot["library"]["entries"][0]["state"], "interrupted");
    next.get(
        "repair_recording",
        json!({"recording": notice["action"]["recording"]}),
    );
    next.wait("the repair", || {
        next.snapshot()["library"]["entries"]
            .as_array()
            .unwrap()
            .len()
            == 2
    });
    let repaired = next.snapshot()["library"]["entries"][0].clone();
    assert!(probe(repaired["path"].as_str().unwrap()).duration_ms > 200);
    assert!(path.exists(), "the original stays");
}

#[test]
fn clips_are_cut_out_of_recordings() {
    let app = app();
    app.add_color();
    app.get("start_recording", json!({}));
    let entries = || {
        app.snapshot()["library"]["entries"]
            .as_array()
            .unwrap()
            .clone()
    };
    let id = entries()[0]["id"].clone();
    let recording = RecordingId::from(id.as_str().unwrap());
    assert!(app.call("clip_source", json!({"recording": id})).is_err());
    assert!(app.studio.recording_file(&recording).is_err());
    app.recorded(1500);
    app.get("stop_recording", json!({}));
    app.wait("the recording", || entries()[0]["state"] == "complete");

    let source = app.get("clip_source", json!({"recording": id}));
    assert_eq!(source["size"], json!({"width": 640, "height": 360}));
    assert!(source["duration_ms"].as_u64().unwrap() > 1200, "{source}");
    assert_eq!(source["tracks"].as_array().unwrap().len(), 1);

    // What the window shows while the user chooses.
    let file = app.studio.recording_file(&recording).unwrap();
    assert_eq!(entries()[0]["path"], file.to_str().unwrap());
    for exact in [false, true] {
        let jpeg = app.studio.recording_picture(&recording, 700, 90, exact);
        let picture = image::load_from_memory(&jpeg.unwrap()).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (160, 90));
        let [r, g, b] = picture.get_pixel(80, 45).0;
        assert!(r > 170 && g < 70 && b < 70, "{r} {g} {b}");
    }
    let unknown = RecordingId::from("../../secret");
    assert_eq!(
        app.studio.recording_file(&unknown).unwrap_err().kind,
        ErrorKind::NotFound
    );

    // Two at the same time.
    for picture in ["vertical_whole", "original"] {
        let clip = json!({
            "start_ms": 200, "end_ms": 1000, "picture": {"type": picture}, "track": 0
        });
        app.get("create_clip", json!({"recording": id, "clip": clip}));
    }
    app.wait("the clips", || entries().len() == 3);
    let all = entries();
    let named = |part: &str| {
        let named = |e: &&Value| e["path"].as_str().unwrap().ends_with(part);
        all.iter()
            .find(named)
            .unwrap_or_else(|| panic!("{part} in {all:?}"))
    };
    for (entry, size) in [
        (named(" (vertical).mp4"), (1080, 1920)),
        (named(" (clip).mp4"), (640, 360)),
    ] {
        assert_eq!(entry["state"], "complete");
        assert_eq!(
            entry["video"]["size"],
            json!({"width": size.0, "height": size.1})
        );
        assert!(
            entry["duration_ms"].as_u64().unwrap().abs_diff(800) < 40,
            "{entry}"
        );
        assert!(entry["note"].as_str().unwrap().starts_with("Part of "));
        let info = probe(entry["path"].as_str().unwrap());
        assert_eq!(info.video().unwrap().height, size.1);
    }
    app.wait("the notices", || {
        let saved = |n: &Notice| n.message.starts_with("Clip saved as ");
        app.notices().into_iter().filter(saved).count() == 2
    });
    // Unusable values reach nothing.
    let clip = json!({"start_ms": 900, "end_ms": 100, "picture": {"type": "copy"}, "track": null});
    let refused = app.call("create_clip", json!({"recording": id, "clip": clip}));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::InvalidInput);

    // Closing the program leaves nothing incomplete behind.
    let files = || std::fs::read_dir(file.parent().unwrap()).unwrap().count();
    let before = files();
    let clip = json!({
        "start_ms": 0, "end_ms": 1200, "picture": {"type": "vertical_whole"}, "track": 0
    });
    app.get("create_clip", json!({"recording": id, "clip": clip}));
    assert_eq!(files(), before + 1);
    app.studio.shutdown();
    assert_eq!(files(), before);
}

#[test]
fn changes_can_be_undone() {
    let app = app();
    let created = app.add_color();
    let (scene, item) = (app.scene(), created["item"].clone());
    let transform = |x: f32| {
        let mut t = app.collection()["scenes"][0]["items"][0]["transform"].clone();
        t["position"] = json!({"x": x, "y": 0.0});
        json!({"type": "set_transform", "scene": scene, "item": item, "transform": t})
    };
    // Dragging produces many changes, which are one step.
    for x in 1..20 {
        app.edit(transform(x as f32));
    }
    let x = || app.collection()["scenes"][0]["items"][0]["transform"]["position"]["x"].clone();
    assert_eq!(x(), 19.0);
    // Switching the scene is not a change that can be undone.
    let second = app.edit(json!({"type": "add_scene", "name": "Second"}))["scene"].clone();
    app.get("switch_scene", json!({"scene": second}));
    app.edit(json!({"type": "rename_scene", "scene": second, "name": "Other"}));
    app.get("undo", json!({}));
    assert_eq!(app.collection()["scenes"][1]["name"], "Second");
    assert_eq!(app.collection()["current_scene"], second);
    app.get("undo", json!({}));
    app.get("undo", json!({}));
    assert_eq!(x(), 0.0);
    app.get("redo", json!({}));
    assert_eq!(x(), 19.0);
    app.get("undo", json!({}));
    app.get("undo", json!({}));
    assert!(app.collection()["sources"].as_array().unwrap().is_empty());
    let scenes = app.snapshot()["scenes"].clone();
    assert_eq!(
        (scenes["can_undo"].clone(), scenes["can_redo"].clone()),
        (json!(false), json!(true))
    );
    app.get("undo", json!({}));

    // Invalid changes are refused and do not count as a step.
    let bad = json!({"edit": {"type": "add_scene", "name": "  "}});
    assert_eq!(
        app.call("edit", bad).unwrap_err().kind,
        ErrorKind::InvalidInput
    );
    assert_eq!(app.snapshot()["scenes"]["can_undo"], false);
}

#[test]
fn the_uninstaller_can_delete_all_stream_keys() {
    let app = app();
    app.get("set_stream_key", json!({"server": "first", "key": "first"}));
    app.get(
        "set_stream_key",
        json!({"server": "second", "key": "other"}),
    );
    app.get("new_profile", json!({"name": "Second"}));
    app.get(
        "set_stream_key",
        json!({"server": "first", "key": "second"}),
    );
    app.get("new_profile", json!({"name": "Third"}));
    let other = "Recadra/stream-key/of-another-copy";
    app.secrets.write(other, "stays").unwrap();
    assert_eq!(app.secrets.0.lock().len(), 4);

    let paths = AppPaths::in_folder(&app.folder.join("data"));
    // The key of a damaged profile must not be left behind either.
    let first = std::fs::read_dir(paths.profiles_dir()).unwrap();
    let first = first.flatten().find(|e| e.path().is_file()).unwrap();
    std::fs::write(first.path(), "damaged").unwrap();
    delete_stream_keys(&paths, &app.secrets).unwrap();
    assert_eq!(app.secrets.0.lock().keys().collect::<Vec<_>>(), [other]);
}

/// Everything below a folder with its content.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        match entry.path() {
            path if path.is_dir() => found.extend(files(&path)),
            path => found.push((path.clone(), std::fs::read(path).unwrap())),
        }
    }
    found.sort();
    found
}

/// Settings, two profiles with stream keys and a scene, as version 0.2.0 left them.
fn former_data() -> (tempfile::TempDir, PathBuf, Secrets, [ProfileId; 2], Value) {
    let dir = tempfile::tempdir().unwrap();
    let app = start(dir.path(), Secrets::default());
    app.add_color();
    let id = |app: &App| {
        ProfileId(
            app.snapshot()["profile"]["profile"]["id"]
                .as_str()
                .unwrap()
                .into(),
        )
    };
    let first = id(&app);
    app.get(
        "set_stream_key",
        json!({"server": "first", "key": "first-key"}),
    );
    app.get("new_profile", json!({"name": "Second"}));
    let second = id(&app);
    app.get(
        "set_stream_key",
        json!({"server": "first", "key": "second-key"}),
    );
    let scenes = app.collection();
    app.studio.shutdown();

    let config = AppPaths::in_folder(&dir.path().join("data")).config;
    let mut documents = 0;
    for (path, content) in files(&config) {
        let text = String::from_utf8(content).unwrap();
        documents += text.matches("\"format\": \"recadra/").count();
        std::fs::write(path, text.replace("\"recadra/", "\"rift-studio/")).unwrap();
    }
    assert!(
        documents >= 5,
        "settings, recordings, two profiles and scenes"
    );
    let secrets = Secrets::default();
    for (name, key) in app.secrets.0.lock().iter() {
        let former = name.replace("Recadra/", "Rift Studio/");
        assert_ne!(*name, former);
        secrets.write(&former, key).unwrap();
    }
    (dir, config, secrets, [first, second], scenes)
}

#[test]
fn everything_from_before_the_new_name_is_taken_over_once() {
    let (dir, former, secrets, [first, second], scenes) = former_data();
    let before = files(&former);
    let mut paths = AppPaths::in_folder(&dir.path().join("new"));
    paths.former = Some(former.clone());
    let probe: Arc<Probe> = Arc::new(|_: &EncoderInfo| EncoderState::NotIncluded);
    let run = || {
        start_in(
            paths.clone(),
            dir.path(),
            secrets.clone(),
            probe.clone(),
            true,
        )
    };

    let app = run();
    let snapshot = app.snapshot();
    assert_eq!(snapshot["profile"]["profile"]["id"], json!(second));
    assert_eq!(snapshot["profile"]["stream_keys_saved"], json!(["first"]));
    assert_eq!(snapshot["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(app.collection(), scenes);
    let notice = &snapshot["notices"][0];
    assert_eq!(notice["level"], "info");
    let message = notice["message"].as_str().unwrap();
    assert!(
        message.contains("Rift Studio is now called Recadra"),
        "{message}"
    );
    // The key of the profile that is not open was copied as well.
    let key =
        |name: &str, id: &ProfileId| secrets.read(&format!("{name}/stream-key/{id}")).unwrap();
    for (id, value) in [(&first, "first-key"), (&second, "second-key")] {
        assert_eq!(key("Recadra", id).as_deref(), Some(value));
        assert_eq!(
            key("Rift Studio", id).as_deref(),
            Some(value),
            "the old one stays"
        );
    }
    app.get("delete_stream_key", json!({"server": "first"}));
    app.studio.shutdown();
    assert!(files(&former) == before, "the old data must not change");

    // A key that was deleted must not come back.
    let again = run();
    let snapshot = again.snapshot();
    assert_eq!(snapshot["profile"]["stream_keys_saved"], json!([]));
    assert_eq!(snapshot["notices"], json!([]));
    again.get("open_profile", json!({"profile": first}));
    assert_eq!(
        again.snapshot()["profile"]["stream_keys_saved"],
        json!(["first"])
    );
}

#[test]
fn a_portable_copy_keeps_its_data_and_stream_keys() {
    let (dir, _, secrets, [first, second], scenes) = former_data();
    let name = |id: &ProfileId| format!("Recadra/stream-key/{id}");
    secrets.write(&name(&first), "newer-key").unwrap();
    let app = start(dir.path(), secrets.clone());
    let snapshot = app.snapshot();
    assert_eq!(snapshot["profile"]["stream_keys_saved"], json!(["first"]));
    assert_eq!(
        snapshot["notices"],
        json!([]),
        "nothing that needs attention"
    );
    assert_eq!(app.collection(), scenes);
    let key = |id: &ProfileId| secrets.read(&name(id)).unwrap().unwrap();
    assert_eq!(key(&second), "second-key");
    assert_eq!(key(&first), "newer-key", "an old key must not replace it");
}

#[test]
fn a_second_server_has_an_address_and_a_key_of_its_own() {
    let app = app();
    let change = |second: Value| {
        let mut profile = app.snapshot()["profile"]["profile"].clone();
        // Nobody listens there.
        profile["streaming"]["server"] = json!("rtmp://127.0.0.1:1/first");
        profile["streaming"]["second"] = second;
        app.call("set_profile", json!({"profile": profile}))
    };
    let problem = || app.call("start_streaming", json!({})).unwrap_err().message;
    app.get("set_stream_key", json!({"server": "first", "key": "1-key"}));
    change(json!({"enabled": true, "server": " "})).unwrap();
    assert!(problem().contains("address of the second server"));
    let wrong = change(json!({"enabled": true, "server": "http://example.com/live"}));
    assert_eq!(wrong.unwrap_err().kind, ErrorKind::InvalidInput);
    change(json!({"enabled": true, "server": "rtmp://127.0.0.1:1/second"})).unwrap();
    assert!(problem().contains("stream key of the second server"));

    app.get(
        "set_stream_key",
        json!({"server": "second", "key": "2-key"}),
    );
    let saved = || app.snapshot()["profile"]["stream_keys_saved"].clone();
    assert_eq!(saved(), json!(["first", "second"]));
    let refused = problem();
    assert!(refused.contains("rtmp://127.0.0.1:1/"), "{refused}");
    assert!(!refused.contains("-key"), "{refused}");

    app.get("delete_stream_key", json!({"server": "second"}));
    assert_eq!(saved(), json!(["first"]));
    assert_eq!(app.secrets.0.lock().values().collect::<Vec<_>>(), ["1-key"]);
    // Without the second server, its key is not needed.
    change(json!({"enabled": false, "server": "rtmp://127.0.0.1:1/second"})).unwrap();
    assert!(!problem().contains("second"));
}

#[test]
fn a_stream_key_that_cannot_be_copied_is_reported() {
    let (dir, _, secrets, ..) = former_data();
    *secrets.1.lock() = true;
    let app = start(dir.path(), secrets);
    let snapshot = app.snapshot();
    assert_eq!(snapshot["profile"]["stream_keys_saved"], json!([]));
    let notice = &snapshot["notices"][0];
    assert_eq!(notice["level"], "warning");
    let message = notice["message"].as_str().unwrap();
    assert!(message.contains("Enter it again"), "{message}");
}

#[test]
fn profiles_and_scenes_are_managed_and_exchanged() {
    let app = app();
    let export = app.folder.join("export");
    std::fs::create_dir(&export).unwrap();
    app.get(
        "set_stream_key",
        json!({"server": "first", "key": "first-key"}),
    );
    app.get(
        "set_stream_key",
        json!({"server": "second", "key": "second-key"}),
    );
    let first = app.snapshot()["profile"]["profile"]["id"].clone();
    let name = app.get(
        "suggest_name",
        json!({"base": "Default", "collection": false}),
    );
    assert_eq!(name, "Default 2");
    app.get("duplicate_profile", json!({"name": name}));
    let snapshot = app.snapshot();
    assert_eq!(
        snapshot["profile"]["stream_keys_saved"],
        json!([]),
        "keys are not copied"
    );
    assert_eq!(
        snapshot["profile"]["profile"]["video"]["base"]["width"],
        640
    );
    assert_eq!(snapshot["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(
        app.call("new_profile", json!({"name": "default"}))
            .unwrap_err()
            .kind,
        ErrorKind::AlreadyExists
    );

    // Export and import
    app.window
        .answers
        .lock()
        .extend([Some(export.clone()), Some(export.join("Default 2.json"))]);
    app.get("export_profile", json!({}));
    let imported = app.get("import_profile", json!({}));
    assert_eq!(imported["name"], "Default 3");
    app.window.answers.lock().push_back(None);
    assert_eq!(app.get("import_profile", json!({})), Value::Null);
    // The wrong kind of file is recognized.
    app.window
        .answers
        .lock()
        .push_back(Some(export.join("Default 2.json")));
    assert!(app.call("import_collection", json!({})).is_err());

    // Deleting a profile also deletes its keys.
    app.get("delete_profile", json!({"profile": first}));
    assert!(app.secrets.0.lock().is_empty());
    let current = app.snapshot()["profile"]["profile"]["id"].clone();
    app.get("delete_profile", json!({"profile": imported["id"]}));
    assert!(
        app.call("delete_profile", json!({"profile": current}))
            .is_err()
    );

    // Scenes
    app.add_color();
    app.window.answers.lock().push_back(Some(export.clone()));
    app.get("export_collection", json!({}));
    app.get("new_collection", json!({"name": "Empty"}));
    assert!(app.collection()["sources"].as_array().unwrap().is_empty());
    app.get("rename_collection", json!({"name": "Still empty"}));
    app.window
        .answers
        .lock()
        .push_back(Some(export.join("Scenes.json")));
    let imported = app.get("import_collection", json!({}));
    app.get("open_collection", json!({"collection": imported["id"]}));
    assert_eq!(app.collection()["sources"][0]["name"], "Background");
    let names: Vec<_> = app.snapshot()["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Scenes", "Scenes 2", "Still empty"]);
    app.get("delete_collection", json!({"collection": imported["id"]}));
    assert_eq!(app.snapshot()["collections"].as_array().unwrap().len(), 2);
}

#[test]
fn a_server_address_is_checked_when_it_is_saved() {
    let app = app();
    let profile = app.snapshot()["profile"]["profile"].clone();
    let save = |server: &str| {
        let mut changed = profile.clone();
        changed["streaming"]["server"] = json!(server);
        app.call("set_profile", json!({"profile": changed}))
    };
    let server = || app.snapshot()["profile"]["profile"]["streaming"]["server"].clone();
    for wrong in [
        "https://live.example.com/app",
        "rtmps://live.example.com",
        "rtmps://me:secret-word@live.example.com/app",
        "rtmp://live.example.com/app?token=secret-word",
    ] {
        let error = save(wrong).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{wrong}");
        assert!(!format!("{error:?}").contains("secret-word"), "{error:?}");
        assert_eq!(server(), "");
    }
    save("rtmps://live.example.com/app").unwrap();
    assert_eq!(server(), "rtmps://live.example.com/app");
    // It can be removed again.
    save("").unwrap();
    assert_eq!(server(), "");
}

#[test]
fn the_interface_cannot_choose_which_page_is_opened() {
    let app = app();
    for wrong in [
        "https://example.com",
        r"C:\Windows\System32\calc.exe",
        "YouTube",
        "",
    ] {
        let error = app
            .call("open_key_page", json!({"service": wrong}))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{wrong}");
    }
}

#[test]
fn hotkeys_do_what_they_promise() {
    let app = app();
    app.add_color();
    let second = app.edit(json!({"type": "add_scene", "name": "Second"}))["scene"].clone();
    let microphone = app.edit(json!({
        "type": "add_global_audio", "name": "Test",
        "kind": {"type": "audio_input", "settings": {"device_id": "missing", "device_name": "None"}}
    }))["source"]
        .clone();
    let perform = |action: Value| app.get("perform", json!({"action": action}));
    perform(json!({"type": "next_scene"}));
    assert_eq!(app.collection()["current_scene"], second);
    perform(json!({"type": "next_scene"}));
    perform(json!({"type": "previous_scene"}));
    assert_eq!(app.collection()["current_scene"], second);
    perform(json!({"type": "toggle_mute", "source": microphone}));
    let muted = || {
        let sources = app.collection()["sources"].clone();
        sources
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == microphone)
            .unwrap()["audio"]["muted"]
            .clone()
    };
    assert_eq!(muted(), true);
    perform(json!({"type": "unmute", "source": microphone}));
    assert_eq!(muted(), false);
    perform(json!({"type": "toggle_recording"}));
    app.wait("the recording", || app.phase("recorder") == "recording");
    perform(json!({"type": "start_recording"}));
    app.recorded(300);
    perform(json!({"type": "toggle_recording"}));
    app.wait("the end", || app.phase("recorder") == "idle");
    perform(json!({"type": "screenshot"}));
    app.wait("the screenshot", || {
        app.notices()
            .iter()
            .any(|n| n.message.starts_with("Screenshot saved"))
    });
    // Hotkeys of other scene collections do nothing.
    perform(json!({"type": "switch_scene", "scene": "gone"}));
    perform(json!({"type": "mute", "source": "gone"}));
    // Missing settings are explained.
    perform(json!({"type": "start_streaming"}));
    app.wait("the explanation", || {
        app.notices().iter().any(|n| n.message.contains("server"))
    });
    let errors = app
        .notices()
        .into_iter()
        .filter(|n| n.level == NoticeLevel::Error)
        .count();
    assert_eq!(errors, 1, "{:?}", app.notices());

    // Conflicts are reported, and combinations are free while a new one is chosen.
    let mut settings = app.snapshot()["settings"].clone();
    settings["hotkeys"] = json!([
        {"action": {"type": "screenshot"}, "keys": "Ctrl+Alt+Shift+F20"},
        {"action": {"type": "next_scene"}, "keys": "ctrl+alt+shift+f20"},
        {"action": {"type": "previous_scene"}, "keys": "Alt+F4"}
    ]);
    app.get("set_settings", json!({"settings": settings}));
    let problems = app.snapshot()["hotkeys"].clone();
    assert_eq!(problems.as_array().unwrap().len(), 2, "{problems}");
    let other = recadra_hotkeys::GlobalHotkeys::start(|_| {}).unwrap();
    let keys: recadra_hotkeys::KeyCombo = "Ctrl+Alt+Shift+F20".parse().unwrap();
    assert!(other.set(vec![keys])[0].is_err());
    app.get("suspend_hotkeys", json!({"suspended": true}));
    assert!(other.set(vec![keys])[0].is_ok());
    app.get("suspend_hotkeys", json!({"suspended": false}));
    let problems = app.snapshot()["hotkeys"].clone();
    assert!(
        problems.to_string().contains("another program"),
        "{problems}"
    );
}

#[test]
fn plugins_are_installed_with_consent_and_applied() {
    let app = app();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/tremolo/plugin.json");
    assert!(app.call("install_plugin", json!({})).is_err());
    app.window.answers.lock().push_back(Some(example));
    let manifest = app.get("choose_plugin", json!({}));
    assert_eq!(manifest["permissions"], json!(["log"]));
    assert!(
        app.snapshot()["plugins"].as_array().unwrap().is_empty(),
        "nothing without consent"
    );
    app.get("install_plugin", json!({}));
    let id = manifest["id"].clone();
    assert_eq!(app.snapshot()["plugins"][0]["enabled"], false);

    let source = app.edit(json!({
        "type": "add_global_audio", "name": "Test",
        "kind": {"type": "audio_input", "settings": {"device_id": "missing", "device_name": "None"}}
    }))["source"]
        .clone();
    app.edit(json!({
        "type": "add_filter", "source": source,
        "kind": {"type": "plugin", "settings": {"plugin_id": id, "params": {"rate": 3.0}}}
    }));
    let problems = || {
        let audio = app.get("status", json!({}))["engine"]["audio"].clone();
        audio[0]["filter_problems"].as_array().map(Vec::len)
    };
    app.wait("the problem", || problems() == Some(1));
    app.get("enable_plugin", json!({"plugin": id, "enabled": true}));
    app.wait("the plugin", || problems() == Some(0));
    app.get("enable_plugin", json!({"plugin": id, "enabled": false}));
    app.wait("the problem again", || problems() == Some(1));
    app.get("remove_plugin", json!({"plugin": id}));
    assert!(app.snapshot()["plugins"].as_array().unwrap().is_empty());
}

#[test]
fn the_window_closes_only_when_nothing_is_lost() {
    let app = app();
    app.add_color();
    assert!(app.studio.may_close());
    app.get("start_recording", json!({}));
    app.recorded(300);
    assert!(!app.studio.may_close());
    assert!(
        app.window
            .events
            .lock()
            .iter()
            .any(|e| e.change == Change::CloseRequested)
    );
    // After the user has agreed, the recording is completed.
    app.get("quit", json!({}));
    assert!(*app.window.closed.lock());
    let next = start(&app.folder, Secrets::default());
    let entry = next.snapshot()["library"]["entries"][0].clone();
    assert_eq!(entry["state"], "complete");
    assert!(probe(entry["path"].as_str().unwrap()).duration_ms > 100);
}

#[test]
fn the_report_helps_without_giving_secrets_away() {
    let app = app();
    app.add_color();
    app.get(
        "set_stream_key",
        json!({"server": "first", "key": "very-secret-key"}),
    );
    tracing::warn!("something with very-secret-key");
    app.wait("the encoder tests", || {
        app.snapshot()["encoders"]["testing"] == false
    });
    let report = || app.get("diagnostics", json!({}));
    app.wait("the first pictures", || {
        report().as_str().unwrap().contains("Color")
    });
    let report = report();
    let report = report.as_str().unwrap();
    println!("{report}");
    let activities = app.window.activities.lock().clone();
    assert!(
        activities.iter().all(|a| *a == Activity::default()),
        "{activities:?}"
    );
    for part in [
        "Windows 1",
        "FFmpeg",
        "Windows Graphics Capture",
        "OpenH264",
        "Color",
        "640 x 360",
    ] {
        assert!(report.contains(part), "{part} is missing");
    }
    let user = std::env::var("USERNAME").unwrap();
    assert!(!report.contains("very-secret-key"));
    assert!(
        !report.contains(&format!(r"Users\{user}")),
        "personal paths are shortened"
    );
    // Unknown commands and arguments are refused.
    assert_eq!(
        app.call("format_disk", json!({})).unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert!(app.call("undo", json!({"path": "C:\\"})).is_err());
    assert_eq!(app.snapshot()["library"]["entries"], json!([]));
}

#[test]
fn dropped_files_become_sources() {
    let app = app();
    let files = ["Logo.PNG", "Intro.mp4", "notes.txt"].map(|n| app.folder.join(n));
    image::RgbImage::new(32, 16).save(&files[0]).unwrap();
    app.studio.add_files(&files);
    let sources = app.collection()["sources"].clone();
    let found: Vec<_> = sources
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap(), s["type"].as_str().unwrap()))
        .collect();
    assert_eq!(found, [("Logo", "image"), ("Intro", "media")]);
    let bounds =
        |i: usize| app.collection()["scenes"][0]["items"][i]["transform"]["bounds"]["mode"].clone();
    let small = bounds(1);
    // A photo that is larger than the canvas is fitted into it.
    let photo = app.folder.join("photo.jpg");
    image::RgbImage::new(1000, 200).save(&photo).unwrap();
    app.studio.add_files(&[photo]);
    assert_ne!(bounds(0), small);
    assert!(
        app.notices()
            .iter()
            .any(|n| n.message.starts_with("notes.txt is not"))
    );
}

#[test]
fn pages_appear_at_their_own_size_if_they_fit() {
    let app = app();
    let scene = app.collection()["current_scene"].clone();
    let base = app.snapshot()["profile"]["profile"]["video"]["base"].clone();
    let [width, height] = ["width", "height"].map(|n| base[n].as_u64().unwrap());
    let add = |settings: Value| {
        let kind = json!({"type": "browser", "settings": settings});
        let edit = json!({"type": "add_source", "scene": scene, "name": "Page", "kind": kind});
        app.call("edit", json!({"edit": edit}))
    };
    let place = |width: u64, height: u64| {
        add(json!({"url": "", "size": {"width": width, "height": height}})).unwrap();
        app.collection()["scenes"][0]["items"][0]["transform"].clone()
    };
    let small = place(width / 2, height / 2);
    assert_eq!(small["align"], "center");
    assert_eq!(small["position"]["x"].as_f64(), Some(width as f64 / 2.0));
    assert!(small["bounds"].is_null());
    assert!(!place(width * 2, height)["bounds"].is_null());
    // Files could show other files of the computer.
    let refused = add(json!({"url": "file:///C:/Windows/win.ini"})).unwrap_err();
    assert!(refused.message.contains("https://"), "{refused}");
}

#[test]
fn a_crash_report_is_mentioned_once() {
    let dir = tempfile::tempdir().unwrap();
    let logs = AppPaths::in_folder(&dir.path().join("data")).logs_dir();
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join("crash-20260101-120000.txt"),
        "thread 'x' panicked",
    )
    .unwrap();
    let first = start(dir.path(), Secrets::default());
    let notice = first.snapshot()["notices"][0].clone();
    assert!(
        notice["message"]
            .as_str()
            .unwrap()
            .contains("internal error"),
        "{notice}"
    );
    assert_eq!(notice["action"]["type"], "reveal_file");
    first.studio.shutdown();
    drop(first);
    let second = start(dir.path(), Secrets::default());
    assert_eq!(second.snapshot()["notices"], json!([]));
}

#[test]
#[ignore = "hardware: needs a graphics card"]
fn the_automatic_encoder_belongs_to_the_card_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let all = Arc::new(|_: &EncoderInfo| EncoderState::Available { fps: 300 });
    let app = start_with(dir.path(), Secrets::default(), all, false);
    let cards = app.get("adapters", json!({}));
    let cards: Vec<_> = cards
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["is_software"] == false)
        .collect();
    let family = |name: &Value| {
        let card = cards.iter().find(|a| a["name"] == *name)?;
        match card["vendor"].as_str()? {
            "nvidia" => Some("nvenc"),
            "intel" => Some("qsv"),
            "amd" => Some("amf"),
            _ => None,
        }
    };
    let mut choices = vec![Value::Null];
    choices.extend(cards.iter().map(|a| a["name"].clone()));
    choices.push(Value::Null);
    for choice in choices {
        let mut settings = app.snapshot()["settings"].clone();
        settings["graphics_adapter"] = choice.clone();
        app.get("set_settings", json!({"settings": settings}));
        app.wait("the encoder of the card in use", || {
            let used = app.get("status", json!({}))["engine"]["graphics"]["adapter"].clone();
            let first = app.snapshot()["encoders"]["reports"][0]["family"].clone();
            (choice.is_null() || used == choice)
                && family(&used).is_some_and(|expected| first == expected)
        });
    }
}
