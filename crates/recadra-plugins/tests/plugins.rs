//! Runs good and bad plugins.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use recadra_audio::{BLOCK, Processor};
use recadra_core::Result;
use recadra_plugins::PluginHost;
use recadra_scenes::FilterKind;
use recadra_scenes::filter::PluginFilter;

const ID: &str = "com.example.test";

/// A plugin that multiplies all samples with its setting. `extra` can replace the body
/// of the processing function.
fn module(process: &str, imports: &str, init: &str) -> String {
    format!(
        r#"(module
            {imports}
            (memory (export "memory") 1)
            (global $gain (mut f32) (f32.const 1))
            (global $calls (mut i32) (i32.const 0))
            (func (export "recadra_api_version") (result i32) (i32.const 2))
            (func (export "recadra_init") (param f32 i32 i32) (result i32) {init} (i32.const 0))
            (func (export "recadra_buffer") (param $c i32) (result i32)
                (i32.mul (local.get $c) (i32.const 1920)))
            (func (export "recadra_set_param") (param i32 f32)
                (global.set $gain (local.get 1)))
            (func (export "recadra_latency") (result i32) (i32.const 7))
            (func (export "recadra_process") (param $n i32) (local $i i32) {process})
        )"#
    )
}

const GAIN: &str = r"
    (loop $next
        (f32.store (local.get $i)
            (f32.mul (f32.load (local.get $i)) (global.get $gain)))
        (f32.store offset=1920 (local.get $i)
            (f32.mul (f32.load offset=1920 (local.get $i)) (global.get $gain)))
        (local.set $i (i32.add (local.get $i) (i32.const 4)))
        (br_if $next (i32.lt_u (local.get $i) (i32.mul (local.get $n) (i32.const 4)))))";

fn package(folder: &Path, wat: &str, permissions: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("test.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let manifest = folder.join("plugin.json");
    let text = format!(
        r#"{{"api": 2, "id": "{ID}", "name": "Test", "version": "1", "kind": "audio_filter",
            "module": "test.wasm", "permissions": [{permissions}],
            "params": [{{"id": "gain", "name": "Gain", "min": 0, "max": 4, "default": 2}}]}}"#
    );
    std::fs::write(&manifest, text).unwrap();
    manifest
}

struct Fixture {
    _dir: tempfile::TempDir,
    host: Arc<PluginHost>,
}

/// Installs a module without testing it first.
fn installed(wat: &str, permissions: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    package(&dir.path().join(ID), wat, permissions);
    let host = PluginHost::open(dir.path(), &[ID.to_owned()]);
    Fixture { _dir: dir, host }
}

fn filter(gain: Option<f32>) -> PluginFilter {
    PluginFilter {
        plugin_id: ID.into(),
        params: gain.map(|g| ("gain".to_owned(), g)).into_iter().collect(),
    }
}

fn create(host: &Arc<PluginHost>, filter: &PluginFilter) -> Result<Box<dyn Processor>> {
    (host.factory())(filter, 2)
}

fn block() -> Vec<Vec<f32>> {
    vec![vec![0.25; BLOCK], vec![-0.125; BLOCK]]
}

fn problem(host: &PluginHost) -> Option<String> {
    host.list()[0].problem.clone()
}

#[test]
fn a_plugin_changes_the_sound() {
    let fixture = installed(&module(GAIN, "", ""), "");
    let mut plugin = create(&fixture.host, &filter(None)).unwrap();
    assert_eq!(plugin.latency(), 7);
    let mut audio = block();
    plugin.process(&mut audio);
    assert_eq!(audio, vec![vec![0.5; BLOCK], vec![-0.25; BLOCK]]);
    // Settings change without a restart and stay within their range.
    assert!(plugin.configure(&FilterKind::Plugin(filter(Some(100.0)))));
    let mut audio = block();
    plugin.process(&mut audio);
    assert_eq!(audio[0][0], 1.0);
    // Shorter blocks are possible.
    let mut audio = vec![vec![0.25; 100]; 2];
    plugin.process(&mut audio);
    assert_eq!(audio[1], vec![1.0; 100]);
    assert_eq!(problem(&fixture.host), None);
}

#[test]
fn a_broken_plugin_is_switched_off_and_the_sound_continues() {
    let after_one_call = |then: &str| {
        format!(
            "(global.set $calls (i32.add (global.get $calls) (i32.const 1)))
             (if (i32.gt_u (global.get $calls) (i32.const 1)) (then {then}))"
        )
    };
    let cases = [
        ("(unreachable)", "internal error"),
        ("(loop $forever (br $forever))", "computing time"),
        (
            "(drop (f32.load (i32.const 100000000)))",
            "memory that does not exist",
        ),
        ("(f32.store (i32.const 0) (f32.const nan))", "invalid sound"),
        ("(f32.store (i32.const 4) (f32.const inf))", "invalid sound"),
    ];
    for (body, expected) in cases {
        let fixture = installed(&module(&after_one_call(body), "", ""), "");
        let mut plugin = create(&fixture.host, &filter(None)).unwrap();
        for n in 0..5 {
            let start = Instant::now();
            let mut audio = block();
            plugin.process(&mut audio);
            assert_eq!(audio, block(), "call {n} of {body}");
            assert!(start.elapsed().as_millis() < 200, "{body} blocks the sound");
        }
        let problem = problem(&fixture.host).expect(body);
        assert!(problem.contains(expected), "{body}: {problem}");
        // Changing a setting starts it again.
        assert!(!plugin.configure(&FilterKind::Plugin(filter(Some(1.0)))));
        create(&fixture.host, &filter(None)).unwrap();
        assert_eq!(fixture.host.list()[0].problem, None);
    }
}

#[test]
fn plugins_that_cannot_start_are_explained() {
    let import = |module: &str, name: &str| {
        format!(r#"(import "{module}" "{name}" (func $log (param i32 i32)))"#)
    };
    let good = module(GAIN, "", "");
    let cases = [
        (
            module(GAIN, "", "(loop $forever (br $forever))"),
            "computing time",
        ),
        (module(GAIN, "", "(return (i32.const 5))"), "2 channels"),
        (
            module(GAIN, &import("wasi_snapshot_preview1", "fd_write"), ""),
            "fd_write",
        ),
        (
            module(GAIN, &import("recadra", "log"), ""),
            "without asking",
        ),
        (
            good.replace("\"recadra_process\"", "\"other\""),
            "recadra_process",
        ),
        (
            good.replace("(result i32) (i32.const 2))", "(result i32) (i32.const 1))"),
            "version 1",
        ),
        (
            good.replace("(i32.const 1920)))", "(i32.const 65000)))"),
            "outside of its memory",
        ),
        (
            good.replace("(export \"memory\") 1", "(export \"memory\") 1000"),
            "",
        ),
    ];
    for (wat, expected) in cases {
        let fixture = installed(&wat, "");
        let error = match create(&fixture.host, &filter(None)) {
            Err(e) => e,
            Ok(_) => panic!("it must not start: {expected}"),
        };
        assert!(
            error.log_line().contains(expected),
            "{expected}: {}",
            error.log_line()
        );
        assert!(problem(&fixture.host).is_some());
    }
}

#[test]
fn memory_is_limited_and_logging_needs_permission() {
    // Growing beyond the limit fails inside the plugin, which can handle it.
    let grow = "(if (i32.ne (memory.grow (i32.const 1000)) (i32.const -1)) (then unreachable))";
    let log = r#"(import "recadra" "log" (func $log (param i32 i32)))"#;
    let talk = format!(
        "{grow} (call $log (i32.const 0) (i32.const 10)) (call $log (i32.const -1) (i32.const -1))"
    );
    let fixture = installed(&module(&talk, log, ""), "\"log\"");
    let mut plugin = create(&fixture.host, &filter(None)).unwrap();
    for _ in 0..100 {
        let mut audio = block();
        plugin.process(&mut audio);
    }
    assert_eq!(problem(&fixture.host), None);
}

#[test]
fn plugins_are_installed_updated_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("plugins");
    let host = PluginHost::open(&folder, &[]);
    assert!(host.list().is_empty());

    let source = package(&dir.path().join("source"), &module(GAIN, "", ""), "");
    assert_eq!(host.inspect(&source).unwrap().name, "Test");
    host.install(&source).unwrap();
    assert!(!host.list()[0].enabled, "plugins start switched off");
    let error = create(&host, &filter(None)).err().unwrap();
    assert!(error.message.contains("switched off"), "{}", error.message);
    host.set_enabled(&[ID.to_owned()]);
    create(&host, &filter(None)).unwrap();

    // The same plugin again is an update.
    host.install(&source).unwrap();
    assert_eq!(host.list().len(), 1);
    // A broken one is refused and changes nothing.
    let broken = package(
        &dir.path().join("broken"),
        &module("(unreachable)", "", ""),
        "",
    );
    assert!(
        host.install(&broken)
            .unwrap_err()
            .log_line()
            .contains("internal error")
    );
    let again = PluginHost::open(&folder, &[ID.to_owned()]);
    create(&again, &filter(None)).unwrap();

    // Foreign files survive when a plugin is removed.
    let notes = folder.join(ID).join("notes.txt");
    std::fs::write(&notes, "mine").unwrap();
    host.remove(ID).unwrap();
    assert!(notes.exists() && host.list().is_empty());
    assert!(host.remove(ID).is_err() && host.remove("../source").is_err());
    host.rescan();
    assert!(host.list().is_empty() && source.exists());
}

#[test]
fn unreadable_plugins_are_listed_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("com.example.bad");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("plugin.json"), "{}").unwrap();
    package(&dir.path().join("wrong-name"), &module(GAIN, "", ""), "");
    let host = PluginHost::open(dir.path(), &[]);
    let list = host.list();
    assert_eq!(list.len(), 2);
    assert!(list[0].problem.as_ref().unwrap().contains("not valid"));
    assert!(list[1].problem.as_ref().unwrap().contains(ID));
}

#[test]
fn the_example_plugin_works() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/tremolo");
    let dir = tempfile::tempdir().unwrap();
    let host = PluginHost::open(dir.path(), &["dev.recadra.tremolo".to_owned()]);
    let manifest = host.install(&example.join("plugin.json")).unwrap();
    let filter = PluginFilter {
        plugin_id: manifest.id,
        params: [("rate".to_owned(), 10.0), ("depth".to_owned(), 1.0)].into(),
    };
    let mut plugin = create(&host, &filter).unwrap();
    let start = Instant::now();
    // One second contains ten periods between full volume and silence.
    let mut peaks = Vec::new();
    for _ in 0..100 {
        let mut audio = vec![vec![1.0; BLOCK]; 2];
        plugin.process(&mut audio);
        assert_eq!(audio[0], audio[1]);
        peaks.push(audio[0].iter().copied().fold(0.0f32, f32::max));
    }
    let time = start.elapsed();
    println!("{} us per block", time.as_micros() / 100);
    assert!(
        peaks.iter().any(|p| *p > 0.99) && peaks.iter().any(|p| *p < 0.2),
        "{peaks:?}"
    );
    assert!(host.list()[0].problem.is_none());
}
