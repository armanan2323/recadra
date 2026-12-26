//! Makes recordings the way the application does.

#[path = "../../recadra-encoding/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::{setup, temp, wait_for};
use crossbeam_channel::{Receiver, unbounded};
use recadra_core::{ErrorKind, FrameRate, Rgba, Size};
use recadra_encoding::{
    DiskLimits, EncoderReport, EncoderState, JobState, detect, remux_recording,
};
use recadra_engine::recorder::{save_screenshot, screenshot_name};
use recadra_engine::*;
use recadra_ffmpeg::probe;
use recadra_project::{
    AudioCodec, AudioMixSettings, Container, RecordingEntry, RecordingSettings, RecordingState,
    VideoCodec, VideoSettings,
};
use recadra_scenes::source::ColorSettings;
use recadra_scenes::{SceneCollection, SourceKind, Transform};

const SIZE: Size = Size::new(640, 360);
const LIMITS: DiskLimits = DiskLimits {
    warn_mb: 1,
    stop_mb: 1,
};

fn engine() -> Arc<Engine> {
    setup();
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let color = ColorSettings {
        color: Rgba {
            r: 200,
            g: 100,
            b: 50,
            a: 255,
        },
        size: SIZE,
    };
    collection
        .add_source(
            &scene,
            "Color",
            SourceKind::Color(color),
            Transform::default(),
        )
        .unwrap();
    let engine = Engine::start(EngineOptions {
        video: VideoSettings {
            base: SIZE,
            output: SIZE,
            fps: FrameRate::whole(30),
            ..Default::default()
        },
        audio: AudioMixSettings::default(),
        adapter: None,
        software: true,
        collection: Arc::new(collection),
        plugins: Arc::new(|_, _| Err(recadra_core::Error::unsupported("no plugins"))),
        browser_data: std::path::PathBuf::new(),
    });
    Arc::new(engine.unwrap())
}

fn reports() -> Vec<EncoderReport> {
    detect(None, "", |info| match info.id {
        "libopenh264" => EncoderState::Available { fps: 300 },
        "h264_amf" => EncoderState::Failed {
            reason: "No AMD graphics card.".into(),
        },
        _ => EncoderState::NotIncluded,
    })
}

fn request(folder: &Path, change: impl FnOnce(&mut RecordingSettings)) -> RecordingRequest {
    let mut settings = RecordingSettings {
        directory: folder.display().to_string(),
        filename: "{scene} {resolution}".into(),
        ..Default::default()
    };
    change(&mut settings);
    RecordingRequest {
        settings,
        scene: "Intro: part 1".into(),
        profile: "Main".into(),
        limits: LIMITS,
        encoders: reports(),
    }
}

fn recorder(engine: &Arc<Engine>) -> (Recorder, Receiver<RecordingEvent>) {
    let (tx, rx) = unbounded();
    let recorder = Recorder::new(engine.clone(), move |event| {
        let _ = tx.send(event);
    });
    (recorder, rx)
}

fn next(events: &Receiver<RecordingEvent>) -> RecordingEvent {
    events
        .recv_timeout(Duration::from_secs(20))
        .expect("no event")
}

fn started(events: &Receiver<RecordingEvent>) -> RecordingEntry {
    match next(events) {
        RecordingEvent::Started(entry) => entry,
        other => panic!("{other:?}"),
    }
}

fn ended(events: &Receiver<RecordingEvent>) -> (RecordingEntry, Option<recadra_core::Error>) {
    match next(events) {
        RecordingEvent::Ended { entry, error } => (entry, error),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_recording_goes_through_all_states() {
    let (dir, _) = temp("");
    let engine = engine();
    let (recorder, events) = recorder(&engine);
    assert_eq!(recorder.status().phase, RecorderPhase::Idle);
    assert_eq!(recorder.stop().unwrap_err().kind, ErrorKind::InvalidState);

    let request = request(&dir.path().join("new folder"), |s| {
        s.tracks = 0b101;
        s.remux_to_mp4 = true;
    });
    let entry = recorder.start(&request).unwrap();
    assert_eq!(started(&events), entry);
    assert!(
        entry
            .path
            .ends_with(r"new folder\Intro_ part 1 640x360.mkv"),
        "{}",
        entry.path
    );
    assert_eq!(entry.state, RecordingState::Recording);
    assert_eq!(
        (entry.video.codec.as_str(), entry.video.size),
        ("H.264", SIZE)
    );
    assert_eq!(
        recorder.start(&request).unwrap_err().kind,
        ErrorKind::InvalidState
    );

    let recorded = |s: &RecorderStatus| s.recording.as_ref().map_or(0, |r| r.output.duration_ms);
    wait_for("half a second", || recorded(&recorder.status()) > 500);
    let status = recorder.status();
    assert_eq!(status.phase, RecorderPhase::Recording);
    let recording = status.recording.unwrap();
    assert_eq!((&recording.id, &recording.path), (&entry.id, &entry.path));
    assert!(recording.free_bytes > 0, "{recording:?}");

    recorder.set_paused(true).unwrap();
    wait_for("the pause", || {
        recorder.status().phase == RecorderPhase::Paused
    });
    let paused = recorded(&recorder.status());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(recorded(&recorder.status()), paused);
    recorder.set_paused(false).unwrap();
    wait_for("another half second", || {
        recorded(&recorder.status()) > paused + 500
    });
    recorder.stop().unwrap();
    recorder.stop().unwrap();

    let (done, error) = ended(&events);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        (done.state, &done.id),
        (RecordingState::Complete, &entry.id)
    );
    assert!(
        (paused + 500..paused + 1500).contains(&done.duration_ms),
        "{done:?}"
    );
    assert_eq!(
        done.size_bytes,
        std::fs::metadata(&done.path).unwrap().len()
    );
    assert!(recorder.is_idle() && !engine.is_busy());
    let info = probe(Path::new(&done.path)).unwrap();
    assert_eq!(info.audio_streams().count(), 2);
    assert!(
        info.duration_ms.abs_diff(done.duration_ms) < 60,
        "{info:?} {done:?}"
    );

    // The same name is never overwritten.
    let second = recorder.start(&request).unwrap();
    assert!(second.path.ends_with("640x360 (2).mkv"), "{}", second.path);
    assert!(recorder.finish(Duration::from_secs(20)));

    let (tx, rx) = unbounded();
    remux_recording(Path::new(&done.path), Container::Mp4, move |end| {
        let _ = tx.send(end.clone());
    })
    .unwrap();
    match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
        JobState::Done { path } => {
            assert!(path.ends_with(".mp4"));
            assert_eq!(probe(Path::new(&path)).unwrap().audio_streams().count(), 2);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn finishing_includes_the_report_about_the_end() {
    let (dir, _) = temp("");
    let engine = engine();
    let reported = Arc::new(AtomicBool::new(false));
    let done = reported.clone();
    let recorder = Recorder::new(engine.clone(), move |event| {
        if let RecordingEvent::Ended { .. } = event {
            // Here, the application saves that the recording is complete.
            std::thread::sleep(Duration::from_millis(300));
            done.store(true, Ordering::Release);
        }
    });
    recorder.start(&request(dir.path(), |_| {})).unwrap();
    // The program ends right after this.
    assert!(recorder.finish(Duration::from_secs(20)));
    assert!(reported.load(Ordering::Acquire), "the end is not known yet");
}

#[test]
fn problems_are_explained_and_leave_the_recorder_usable() {
    let (dir, _) = temp("");
    let engine = engine();
    let (recorder, events) = recorder(&engine);
    let fails = |change: fn(&mut RecordingSettings), text: &str| {
        let error = recorder.start(&request(dir.path(), change)).unwrap_err();
        assert!(error.message.contains(text), "{}", error.message);
        assert!(recorder.is_idle() && !engine.is_busy());
    };
    fails(|s| s.video.codec = VideoCodec::Av1, "No encoder");
    fails(
        |s| s.video.encoder = Some("h264_amf".into()),
        "No AMD graphics card",
    );
    fails(
        |s| s.video.encoder = Some("hevc_nvenc".into()),
        "another video format",
    );
    fails(
        |s| (s.container, s.audio_codec) = (Container::Mov, AudioCodec::Flac),
        "MOV files cannot contain FLAC",
    );
    fails(|s| s.filename = "{unknown}".into(), "unknown");
    assert!(events.is_empty());

    // The folder cannot be created, because there is a file with this name.
    let file = dir.path().join("file");
    std::fs::write(&file, "text").unwrap();
    let blocked = request(&file.join("sub"), |_| {});
    match recorder.start(&blocked) {
        Err(e) => assert!(
            e.message.contains("folder could not be created"),
            "{}",
            e.message
        ),
        Ok(entry) => {
            assert_eq!(started(&events).id, entry.id);
            let (entry, error) = ended(&events);
            assert_eq!(entry.state, RecordingState::Failed);
            assert!(
                error
                    .unwrap()
                    .message
                    .contains("folder could not be created")
            );
        }
    }

    // The drive never has this much free space.
    let mut full = request(dir.path(), |_| {});
    full.limits = DiskLimits {
        warn_mb: u64::MAX >> 20,
        stop_mb: u64::MAX >> 20,
    };
    if let Ok(entry) = recorder.start(&full) {
        assert_eq!(started(&events).id, entry.id);
        assert_eq!(ended(&events).1.unwrap().kind, ErrorKind::DiskFull);
    }

    recorder.start(&request(dir.path(), |_| {})).unwrap();
    started(&events);
    std::thread::sleep(Duration::from_millis(200));
    recorder.stop().unwrap();
    assert_eq!(ended(&events).0.state, RecordingState::Complete);
}

#[test]
fn screenshots_are_saved_with_the_right_colors() {
    let (dir, _) = temp("");
    let engine = engine();
    let shot = std::iter::repeat_with(|| engine.screenshot().unwrap())
        .take(200)
        .find(|s| s.pixels[2] == 200)
        .expect("the color source is not visible");
    let folder = dir.path().join("shots");
    let path = save_screenshot(&shot, &folder, &screenshot_name()).unwrap();
    let again = save_screenshot(&shot, &folder, path.file_stem().unwrap().to_str().unwrap());
    assert_ne!(again.unwrap(), path);
    let image = image::open(&path).unwrap().into_rgb8();
    assert_eq!(image.dimensions(), (SIZE.width, SIZE.height));
    assert_eq!(image.get_pixel(320, 180).0, [200, 100, 50]);
}
