//! Makes recordings the way the application does.

#[path = "../../recadra-encoding/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
    // The last pictures before it may still be on their way.
    std::thread::sleep(Duration::from_millis(400));
    let paused = recorded(&recorder.status());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(recorded(&recorder.status()), paused);
    let resumed = Instant::now();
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
    // The pause is not part of it, however long a busy computer needs for the rest.
    let most = paused + resumed.elapsed().as_millis() as u64 + 100;
    assert!(
        (paused + 500..most).contains(&done.duration_ms),
        "{paused} {most} {done:?}"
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
fn a_replay_saves_what_has_just_happened() {
    let (dir, _) = temp("");
    let engine = engine();
    let (tx, ends) = unbounded();
    let replay = Replay::new(engine.clone(), move |error| {
        let _ = tx.send(error);
    });
    let mut request = request(&dir.path().join("clips"), |s| {
        s.replay_seconds = 5;
        s.video.keyframe_interval_s = 20;
        s.tracks = 0b101;
    });
    let save = |request: &RecordingRequest| {
        let mut entry = None;
        replay.save(request, |e| entry = Some(e))?;
        Ok::<_, recadra_core::Error>(entry.unwrap())
    };
    assert_eq!(replay.status().phase, ReplayPhase::Off);
    let error = save(&request).unwrap_err();
    assert!(error.message.contains("The replay is off"), "{error}");
    assert_eq!(replay.stop().unwrap_err().kind, ErrorKind::InvalidState);

    replay.start(&request).unwrap();
    assert!(engine.is_busy());
    assert_eq!(
        replay.start(&request).unwrap_err().kind,
        ErrorKind::InvalidState
    );
    let length = || replay.status().length_ms;
    wait_for("a second", || length() > 1000);
    let status = replay.status();
    assert_eq!((status.phase, status.saving), (ReplayPhase::On, false));
    assert!(status.memory_bytes > 0 && status.output.unwrap().frames >= 30);

    // The name belongs to the moment of saving.
    request.scene = "Boss".into();
    let first = save(&request).unwrap();
    assert!(
        first.path.ends_with(r"clips\Replay Boss 640x360.mkv"),
        "{}",
        first.path
    );
    assert_eq!(first.state, RecordingState::Complete);
    assert_eq!(
        (first.video.codec.as_str(), first.video.size),
        ("H.264", SIZE)
    );
    let path = Path::new(&first.path);
    assert_eq!(first.size_bytes, std::fs::metadata(path).unwrap().len());
    let info = probe(path).unwrap();
    assert_eq!(info.audio_streams().count(), 2);
    assert!(first.duration_ms > 900, "{first:?}");
    assert!(
        info.duration_ms.abs_diff(first.duration_ms) < 150,
        "{info:?} {first:?}"
    );

    // A recording starts and ends without disturbing it.
    let (recorder, events) = recorder(&engine);
    recorder.start(&request).unwrap();
    started(&events);
    wait_for("more", || length() > 3500);
    assert!(recorder.finish(Duration::from_secs(20)));
    let (recording, error) = ended(&events);
    assert!(error.is_none() && recording.path.ends_with(r"clips\Boss 640x360.mkv"));
    assert_eq!(replay.status().phase, ReplayPhase::On);

    // Rare keyframes are fine for recordings, but would keep far too much here.
    replay.set_length(1);
    let shortened = Instant::now();
    while !(900..3100).contains(&length()) {
        // On a busy computer, pictures are left out, and the next keyframe comes later.
        assert!(shortened.elapsed() < Duration::from_secs(8), "{}", length());
        std::thread::sleep(Duration::from_millis(5));
    }
    let second = save(&request).unwrap();
    assert!(second.path.ends_with("640x360 (2).mkv"), "{}", second.path);
    assert!(second.duration_ms < 3200, "{second:?}");

    // Nothing is lost if keys are pressed again while a file is being written.
    let both = std::thread::scope(|scope| {
        let save = || scope.spawn(|| save(&request).unwrap().path);
        [save(), save()].map(|thread| thread.join().unwrap())
    });
    assert_ne!(both[0], both[1]);

    // A problem with one file changes nothing.
    let limits = std::mem::replace(
        &mut request.limits,
        DiskLimits {
            warn_mb: u64::MAX >> 20,
            stop_mb: u64::MAX >> 20,
        },
    );
    let error = save(&request).unwrap_err();
    assert_eq!(error.kind, ErrorKind::DiskFull);
    request.limits = limits;
    save(&request).unwrap();
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        6
    );

    assert!(replay.finish(Duration::from_secs(20)));
    let end = ends.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(end.is_none(), "{end:?}");
    assert!(replay.is_off() && !engine.is_busy());
    assert_eq!(replay.status().memory_bytes, 0);
}

#[test]
fn screenshots_are_saved_with_the_right_colors() {
    let (dir, _) = temp("");
    let engine = engine();
    let mut shot = None;
    wait_for("the color source", || {
        shot = engine.screenshot().ok().filter(|s| s.pixels[2] == 200);
        shot.is_some()
    });
    let shot = shot.unwrap();
    let folder = dir.path().join("shots");
    let path = save_screenshot(&shot, &folder, &screenshot_name()).unwrap();
    let again = save_screenshot(&shot, &folder, path.file_stem().unwrap().to_str().unwrap());
    assert_ne!(again.unwrap(), path);
    let image = image::open(&path).unwrap().into_rgb8();
    assert_eq!(image.dimensions(), (SIZE.width, SIZE.height));
    assert_eq!(image.get_pixel(320, 180).0, [200, 100, 50]);
}
