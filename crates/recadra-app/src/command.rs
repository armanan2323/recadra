//! Commands of the user interface.
//!
//! The table below is the complete interface. It creates the function that runs commands
//! and the TypeScript file `ui/src/bindings/commands.ts`, so both sides always agree.

use recadra_audio::LevelReport;
use recadra_core::{
    CollectionId, Error, ErrorKind, ProfileId, RecordingId, Result, Rgba, SceneId, Size, SourceId,
};
use recadra_devices::{AudioDeviceInfo, AudioFlow, CameraInfo, DisplayInfo, WindowInfo};
use recadra_diagnostics::LogEntry;
use recadra_encoding::{ClipSettings, ClipSource};
use recadra_engine::MediaControl;
use recadra_hotkeys::HotkeyProblem;
use recadra_plugins::PluginManifest;
use recadra_project::{
    AppSettings, HotkeyAction, HotkeyBinding, NamedEntry, Profile, StreamServer,
};
use recadra_scenes::CameraFormat;
use recadra_streaming::StreamService;
use recadra_video::AdapterInfo;
use serde_json::Value;

use crate::edit::{Edit, Edited};
use crate::event::{AppStatus, Snapshot};
use crate::report::FileChoice;
use crate::studio::Studio;

macro_rules! commands {
    ($($(#[doc = $doc:literal])* $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        /// Runs a command of the user interface. Arguments and result are JSON.
        pub fn call(studio: &Studio, command: &str, arguments: Value) -> Result<Value> {
            match command {
                $(stringify!($name) => {
                    #[derive(serde::Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct Arguments { $($arg: $ty),* }
                    let Arguments { $($arg),* } = serde::Deserialize::deserialize(&arguments)
                        .map_err(|e| wrong(command, &e, &arguments))?;
                    let result: $ret = studio.$name($($arg),*)?;
                    serde_json::to_value(result).map_err(|e| wrong(command, &e, &Value::from("")))
                })*
                _ => Err(Error::not_found(format!("There is no command named {command}."))),
            }
        }

        #[cfg(test)]
        fn describe(config: &ts_rs::Config) -> Vec<tests::Description> {
            use ts_rs::TS;
            vec![$(tests::Description {
                name: stringify!($name),
                doc: <[&str]>::join(&[$($doc),*], "\n"),
                arguments: vec![$((stringify!($arg), <$ty as TS>::name(config))),*],
                result: <$ret as TS>::name(config),
            }),*]
        }
    };
}

fn wrong(command: &str, error: &serde_json::Error, arguments: &Value) -> Error {
    let empty = empty_fields(arguments).join(", ");
    tracing::error!(command, %error, empty, "invalid command");
    Error::new(ErrorKind::InvalidInput, "Some of the values are not valid.")
        .with_detail(format!("{command}: {error}"))
}

/// Paths of all fields without a value. JSON has no infinite or undefined numbers and
/// contains `null` in their place, so this shows which calculation went wrong.
fn empty_fields(value: &Value) -> Vec<String> {
    let nested = |name: &str, inner: &Value| -> Vec<String> {
        let join = |rest: String| {
            if rest.is_empty() {
                name.into()
            } else {
                format!("{name}.{rest}")
            }
        };
        empty_fields(inner).into_iter().map(join).collect()
    };
    match value {
        Value::Null => vec![String::new()],
        Value::Object(map) => map
            .iter()
            .flat_map(|(name, inner)| nested(name, inner))
            .collect(),
        Value::Array(list) => list
            .iter()
            .enumerate()
            .flat_map(|(n, inner)| nested(&n.to_string(), inner))
            .collect(),
        _ => Vec::new(),
    }
}

commands! {
    /// Everything the user interface needs at the start.
    snapshot() -> Snapshot;
    status() -> AppStatus;
    /// Sound levels since the previous call.
    levels() -> LevelReport;

    edit(edit: Edit) -> Edited;
    undo() -> ();
    redo() -> ();
    switch_scene(scene: SceneId) -> ();
    control_media(source: SourceId, action: MediaControl) -> ();
    /// Opens a source again, for example after a device was connected.
    reopen_source(source: SourceId) -> ();

    start_recording() -> ();
    pause_recording(paused: bool) -> ();
    stop_recording() -> ();
    take_screenshot() -> ();
    /// Keeps the last seconds in memory from now on.
    start_replay() -> ();
    stop_replay() -> ();
    /// Saves what was kept. Returns when the file is complete.
    save_replay() -> ();
    /// Connects to the servers. Returns when all have accepted the stream.
    start_streaming() -> ();
    /// Ends the stream, or stops connecting.
    stop_streaming() -> ();
    /// Connects again without waiting for the next attempt.
    retry_streaming() -> ();
    set_stream_key(server: StreamServer, key: String) -> ();
    delete_stream_key(server: StreamServer) -> ();
    /// Opens the page of a service that shows the stream key in the browser of the user.
    open_key_page(service: StreamService) -> ();
    /// Tests all encoders again.
    retest_encoders() -> ();

    open_recording(recording: RecordingId) -> ();
    reveal_recording(recording: RecordingId) -> ();
    open_recordings_folder() -> ();
    /// Removes an entry from the list. The file is not touched.
    forget_recording(recording: RecordingId) -> ();
    /// Entries whose file was moved or deleted.
    missing_recordings() -> Vec<RecordingId>;
    /// Copies a recording into an MP4 file without encoding it again.
    convert_recording(recording: RecordingId) -> ();
    /// Creates a complete copy of a recording that was interrupted.
    repair_recording(recording: RecordingId) -> ();
    /// What the user can choose from when cutting a clip.
    clip_source(recording: RecordingId) -> ClipSource;
    /// Creates a new file with a part of a recording.
    create_clip(recording: RecordingId, clip: ClipSettings) -> ();
    cancel_job(job: u32) -> ();
    /// Shows a file in Explorer that a notice refers to.
    reveal_file(file: u32) -> ();

    set_settings(settings: AppSettings) -> ();
    set_profile(profile: Profile) -> ();
    open_profile(profile: ProfileId) -> ();
    new_profile(name: String) -> ();
    duplicate_profile(name: String) -> ();
    delete_profile(profile: ProfileId) -> ();
    export_profile() -> ();
    import_profile() -> Option<NamedEntry>;
    open_collection(collection: CollectionId) -> ();
    new_collection(name: String) -> ();
    duplicate_collection(name: String) -> ();
    rename_collection(name: String) -> ();
    delete_collection(collection: CollectionId) -> ();
    export_collection() -> ();
    import_collection() -> Option<NamedEntry>;
    /// A name for a new profile or scene collection that is not used yet.
    suggest_name(base: String, collection: bool) -> String;

    /// Switches all hotkeys off while the user chooses a new combination.
    suspend_hotkeys(suspended: bool) -> ();
    /// Checks hotkeys before they are saved.
    check_hotkeys(hotkeys: Vec<HotkeyBinding>) -> Vec<HotkeyProblem>;
    /// Does what a hotkey stands for.
    perform(action: HotkeyAction) -> ();

    /// Asks for a plugin and tests it.
    choose_plugin() -> Option<PluginManifest>;
    /// Installs the plugin that was chosen last.
    install_plugin() -> ();
    enable_plugin(plugin: String, enabled: bool) -> ();
    remove_plugin(plugin: String) -> ();
    rescan_plugins() -> ();
    open_plugins_folder() -> ();

    displays() -> Vec<DisplayInfo>;
    windows() -> Vec<WindowInfo>;
    cameras() -> Vec<CameraInfo>;
    camera_formats(camera: String) -> Vec<CameraFormat>;
    audio_devices(flow: AudioFlow) -> Vec<AudioDeviceInfo>;
    fonts() -> Vec<String>;
    adapters() -> Vec<AdapterInfo>;
    /// Asks for a file or folder.
    choose_file(choice: FileChoice) -> Option<String>;

    /// Log entries after the given number.
    logs(after: u64) -> Vec<LogEntry>;
    export_log() -> ();
    open_logs_folder() -> ();
    /// Describes the computer and the state of the application.
    diagnostics() -> String;
    export_diagnostics() -> ();

    /// Position of the preview inside the window in physical pixels.
    set_preview_bounds(x: i32, y: i32, size: Size) -> ();
    /// Matches the area next to the picture and the title bar to the theme.
    set_window_colors(surround: Rgba, title: Rgba, text: Rgba) -> ();
    /// Ends the program. Recordings are completed first.
    quit() -> ();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fmt::Write;

    #[test]
    fn fields_without_a_value_are_found() {
        let arguments = serde_json::json!({
            "edit": { "type": "set_transform", "transform": {
                "bounds": null, "position": { "x": null, "y": 1.5 }, "steps": [1, null, [null]]
            } }
        });
        assert_eq!(
            super::empty_fields(&arguments),
            [
                "edit.transform.bounds",
                "edit.transform.position.x",
                "edit.transform.steps.1",
                "edit.transform.steps.2.0",
            ]
        );
        assert!(super::empty_fields(&serde_json::json!({ "a": [0, "", false, {}] })).is_empty());
    }

    pub struct Description {
        pub name: &'static str,
        pub doc: String,
        pub arguments: Vec<(&'static str, String)>,
        pub result: String,
    }

    fn camel_case(name: &str) -> String {
        let mut words = name.split('_');
        let first = words.next().unwrap_or_default().to_owned();
        words.fold(first, |out, word| {
            out + &word[..1].to_uppercase() + &word[1..]
        })
    }

    /// Types that have a file of their own.
    fn imports(types: &str) -> BTreeSet<String> {
        types
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.starts_with(char::is_uppercase))
            .filter(|word| !matches!(*word, "Array" | "Record" | "Partial"))
            .map(str::to_owned)
            .collect()
    }

    /// Writes the functions that the user interface calls.
    #[test]
    fn export_bindings_commands() {
        let config = ts_rs::Config::from_env();
        let commands = super::describe(&config);
        let mut body = String::new();
        let mut types = BTreeSet::new();
        for c in &commands {
            let list = |f: &dyn Fn(&(&str, String)) -> String| {
                c.arguments.iter().map(f).collect::<Vec<_>>().join(", ")
            };
            let parameters = list(&|(name, ty)| format!("{}: {ty}", camel_case(name)));
            let values = list(&|(name, _)| match camel_case(name) {
                same if same == *name => same,
                other => format!("{name}: {other}"),
            });
            let values = if values.is_empty() {
                "{}".into()
            } else {
                format!("{{ {values} }}")
            };
            types.append(&mut imports(&format!("{parameters} {}", c.result)));
            let doc: Vec<_> = c.doc.lines().map(|l| format!(" *{l}\n")).collect();
            if !doc.is_empty() {
                write!(body, "\n/**\n{} */", doc.concat()).unwrap();
            }
            write!(
                body,
                "\nexport const {} = ({parameters}): Promise<{}> =>\n  call(\"{}\", {values});\n",
                camel_case(c.name),
                c.result,
                c.name
            )
            .unwrap();
        }
        let mut out = String::from(
            "// This file was generated by a test in crates/recadra-app/src/command.rs. \
             Do not edit this file manually.\n\nimport { call } from \"../ipc\";\n",
        );
        for name in types {
            writeln!(out, "import type {{ {name} }} from \"./{name}\";").unwrap();
        }
        out += &body;
        std::fs::write(config.out_dir().join("commands.ts"), out).unwrap();
        // Two commands with the same name would hide each other.
        let names: BTreeSet<_> = commands.iter().map(|c| c.name).collect();
        assert_eq!(names.len(), commands.len());
    }

    /// Writes the values that new sources, filters and profiles start with.
    #[test]
    fn export_bindings_defaults() {
        use recadra_scenes::{AudioSettings, FilterKind, SourceKind, SourceTypeId, Transform};
        let sources = [
            SourceTypeId::Display,
            SourceTypeId::Window,
            SourceTypeId::Game,
            SourceTypeId::Camera,
            SourceTypeId::Image,
            SourceTypeId::Media,
            SourceTypeId::Browser,
            SourceTypeId::Text,
            SourceTypeId::Color,
            SourceTypeId::AudioInput,
            SourceTypeId::AudioOutput,
        ]
        .map(SourceKind::default_for);
        let filters = [
            FilterKind::ColorCorrection(Default::default()),
            FilterKind::ChromaKey(Default::default()),
            FilterKind::Sharpen(Default::default()),
            FilterKind::NoiseSuppression(Default::default()),
            FilterKind::NoiseGate(Default::default()),
            FilterKind::Compressor(Default::default()),
            FilterKind::Expander(Default::default()),
            FilterKind::Limiter(Default::default()),
            FilterKind::HighPass(Default::default()),
            FilterKind::Gain(Default::default()),
        ];
        let mut out = String::from(
            "// This file was generated by a test in crates/recadra-app/src/command.rs. \
             Do not edit this file manually.\n\n\
             import type { AudioSettings } from \"./AudioSettings\";\n\
             import type { FilterKind } from \"./FilterKind\";\n\
             import type { SourceKind } from \"./SourceKind\";\n\
             import type { Transform } from \"./Transform\";\n",
        );
        let mut add = |name: &str, ty: &str, value: serde_json::Value| {
            let json = serde_json::to_string_pretty(&value).unwrap();
            write!(out, "\nexport const {name}: {ty} = {json};\n").unwrap();
        };
        add(
            "SOURCE_DEFAULTS",
            "SourceKind[]",
            serde_json::to_value(sources).unwrap(),
        );
        add(
            "FILTER_DEFAULTS",
            "FilterKind[]",
            serde_json::to_value(filters).unwrap(),
        );
        add(
            "AUDIO_DEFAULTS",
            "AudioSettings",
            serde_json::to_value(AudioSettings::default()).unwrap(),
        );
        add(
            "TRANSFORM_DEFAULTS",
            "Transform",
            serde_json::to_value(Transform::default()).unwrap(),
        );
        std::fs::write(ts_rs::Config::from_env().out_dir().join("defaults.ts"), out).unwrap();
    }
}
