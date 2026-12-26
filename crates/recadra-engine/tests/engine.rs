//! Runs the whole engine with the software graphics device: scenes are played, recorded
//! and compared.

#[path = "../../recadra-encoding/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{
    Clip, analyse, assert_in_sync, audio_config, file_sink, finish, setup, temp, undisturbed,
    video_config, wait_for,
};
use recadra_core::{ErrorKind, FrameRate, InputStatus, Rgba, SceneId, Size, SourceId};
use recadra_encoding::{Outcome, Purpose, find_encoder, video_params};
use recadra_engine::*;
use recadra_ffmpeg::probe;
use recadra_project::{
    AudioCodec, AudioMixSettings, Container, VideoEncoderSettings, VideoSettings,
};
use recadra_scenes::source::{ColorSettings, ImageSettings, TextSettings};
use recadra_scenes::{
    MediaSettings, SceneCollection, SourceKind, Transform, TransitionKind, TransitionSettings,
};

const SIZE: Size = Size::new(640, 360);
const FPS: FrameRate = FrameRate::whole(30);
const RED: Rgba = Rgba {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const BLUE: Rgba = Rgba {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};

fn color(color: Rgba) -> SourceKind {
    SourceKind::Color(ColorSettings { color, size: SIZE })
}

fn start(collection: &SceneCollection) -> Engine {
    setup();
    Engine::start(EngineOptions {
        video: VideoSettings {
            base: SIZE,
            output: SIZE,
            fps: FPS,
            ..Default::default()
        },
        audio: AudioMixSettings::default(),
        adapter: None,
        software: true,
        collection: Arc::new(collection.clone()),
        plugins: Arc::new(|_, _| Err(recadra_core::Error::unsupported("no plugins"))),
        browser_data: std::path::PathBuf::new(),
    })
    .unwrap()
}

fn state(engine: &Engine, id: &SourceId) -> Option<SourceState> {
    engine
        .status()
        .graphics
        .sources
        .into_iter()
        .find(|s| s.source == *id)
}

/// Color in the middle of the canvas.
fn middle(engine: &Engine) -> [u8; 3] {
    let shot = engine.screenshot().unwrap();
    let at = (shot.size.height / 2 * shot.size.width + shot.size.width / 2) as usize * 4;
    let p = &shot.pixels[at..];
    [p[2], p[1], p[0]]
}

fn record(engine: &Engine, path: &Path, tracks: &[usize]) -> Output {
    let request = OutputRequest {
        name: "test",
        size: None,
        audio: (!tracks.is_empty()).then(|| AudioSpec {
            codec: AudioCodec::Aac,
            kbps: 192,
            tracks: tracks.to_vec(),
        }),
        sink: Box::new(file_sink(path, Container::Mkv)),
        on_end: Box::new(|_| {}),
    };
    engine
        .start_output(request, |format| {
            let info = find_encoder("libopenh264").unwrap();
            let settings = VideoEncoderSettings::default();
            Ok(vec![video_params(
                info,
                &settings,
                format,
                Purpose::Recording,
                false,
            )])
        })
        .unwrap()
}

fn complete(output: &Output) {
    output.stop();
    match output
        .wait(Duration::from_secs(30))
        .expect("the recording did not end")
    {
        Outcome::Complete => {}
        Outcome::Failed(e) => panic!("{}", e.log_line()),
    }
}

/// A file with a flash and a beep every 20 frames.
fn write_clip(path: &Path, frames: u64) {
    setup();
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = common::open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(path, Container::Mp4),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    (0..frames).for_each(|tick| clip.play(&session, tick));
    clip.stop(&session, frames);
    finish(&session);
}

fn media(path: &Path, looping: bool) -> SourceKind {
    SourceKind::Media(MediaSettings {
        path: path.display().to_string(),
        looping,
        restart_when_shown: true,
    })
}

#[test]
fn a_played_file_is_recorded_with_picture_and_sound_in_sync() {
    let (_dir, clip) = temp("clip.mp4");
    // Not a multiple of the flash period, so the loop is visible in the result.
    write_clip(&clip, 50);
    let found = undisturbed(|| play_and_record(&clip));
    assert!(found.flashes.len() >= 8, "{found:?}");
    // The length of the file is not a multiple of the frame duration. After the first
    // repetition its pictures are therefore up to half a frame away from their exact
    // time. A cut can also separate a flash from its beep, so one may be missing.
    let near = |t: f64| {
        found
            .beeps
            .iter()
            .map(|b| (b - t).abs())
            .fold(f64::MAX, f64::min)
    };
    let off: Vec<f64> = found.flashes.iter().map(|f| near(*f)).collect();
    assert!(
        off.iter().filter(|o| **o > 18.5).count() <= 1,
        "offsets in ms: {off:?}"
    );
}

/// Records a repeating file with a pause.
fn play_and_record(clip: &Path) -> (common::Found, u64) {
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    collection
        .add_source(&scene, "Background", color(BLUE), Transform::default())
        .unwrap();
    let (video, _) = collection
        .add_source(&scene, "Clip", media(clip, true), Transform::default())
        .unwrap();
    let engine = start(&collection);
    wait_for("the file plays", || {
        state(&engine, &video).is_some_and(|s| s.status == InputStatus::Live)
    });
    assert_eq!(state(&engine, &video).unwrap().size, Some(SIZE));

    let (_dir, path) = temp("recording.mkv");
    let late = engine.status().graphics.lagged;
    let output = record(&engine, &path, &[0]);
    assert!(engine.is_busy());
    let video_settings = VideoSettings {
        fps: FrameRate::whole(60),
        ..Default::default()
    };
    assert_eq!(
        engine.set_video(&video_settings).unwrap_err().kind,
        ErrorKind::InvalidState
    );
    std::thread::sleep(Duration::from_millis(2500));
    output.set_paused(true);
    wait_for("the pause", || output.status().paused);
    std::thread::sleep(Duration::from_millis(730));
    output.set_paused(false);
    std::thread::sleep(Duration::from_millis(2500));
    complete(&output);
    let status = output.status();
    drop(output);
    assert!(!engine.is_busy());

    let found = analyse(&path);
    println!("{status:?}\n{found:?}\n{:?}", engine.status().mixer);
    assert_eq!(found.frames as u64, status.frames);
    assert_eq!(status.dropped, 0);
    assert!((4900..5300).contains(&status.duration_ms), "{status:?}");
    assert!(
        (found.sound_ms - status.duration_ms as f64).abs() < 60.0,
        "{} ms of sound for {} ms",
        found.sound_ms,
        status.duration_ms
    );
    (found, engine.status().graphics.lagged - late)
}

#[test]
fn a_file_that_starts_during_a_recording_is_exactly_in_sync() {
    let (_dir, clip) = temp("clip.mp4");
    write_clip(&clip, 90);
    let mut found = undisturbed(|| record_and_play(&clip));
    // The first picture is bright and already visible before the file plays.
    found.flashes.retain(|f| *f > 700.0);
    found.beeps.retain(|b| *b > 700.0);
    assert!(found.flashes.len() >= 4, "{found:?}");
    assert_in_sync(&found, 3.0);
}

/// Starts a file while recording.
fn record_and_play(clip: &Path) -> (common::Found, u64) {
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let (id, _) = collection
        .add_source(&scene, "Clip", media(clip, false), Transform::default())
        .unwrap();
    let engine = start(&collection);
    let phase = || state(&engine, &id).and_then(|s| s.media).map(|m| m.phase);
    wait_for("the file plays", || phase() == Some(MediaPhase::Playing));
    engine.control_media(id.clone(), MediaControl::Stop);
    let (_dir, path) = temp("recording.mkv");
    let late = engine.status().graphics.lagged;
    let output = record(&engine, &path, &[0]);
    std::thread::sleep(Duration::from_millis(400));
    engine.control_media(id.clone(), MediaControl::Play);
    std::thread::sleep(Duration::from_millis(500));
    wait_for("the end", || phase() == Some(MediaPhase::Ended));
    complete(&output);
    let found = analyse(&path);
    println!("{found:?}");
    (found, engine.status().graphics.lagged - late)
}

#[test]
fn media_can_be_paused_moved_and_restarted() {
    let (_dir, clip) = temp("clip.mp4");
    write_clip(&clip, 150);
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let (id, _) = collection
        .add_source(&scene, "Clip", media(&clip, false), Transform::default())
        .unwrap();
    let engine = start(&collection);
    let status = || state(&engine, &id).and_then(|s| s.media);
    wait_for("playback", || status().is_some_and(|m| m.position_ms > 300));
    let m = status().unwrap();
    assert_eq!(
        (m.phase, m.has_video, m.has_audio),
        (MediaPhase::Playing, true, true)
    );
    assert!(m.duration_ms.abs_diff(5000) < 60, "{m:?}");

    engine.control_media(id.clone(), MediaControl::Pause);
    wait_for("pause", || {
        status().is_some_and(|m| m.phase == MediaPhase::Paused)
    });
    let before = status().unwrap().position_ms;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(status().unwrap().position_ms, before);

    // Frame 40 is bright. While paused, moving shows the picture at the new position.
    let bright = |engine: &Engine| middle(engine)[1] > 130;
    engine.control_media(id.clone(), MediaControl::Seek { position_ms: 1334 });
    wait_for("the bright picture", || bright(&engine));
    engine.control_media(id.clone(), MediaControl::Seek { position_ms: 1500 });
    wait_for("the dark picture", || !bright(&engine));

    engine.control_media(id.clone(), MediaControl::Seek { position_ms: 4500 });
    engine.control_media(id.clone(), MediaControl::Play);
    wait_for("the end", || {
        status().is_some_and(|m| m.phase == MediaPhase::Ended)
    });
    engine.control_media(id.clone(), MediaControl::Restart);
    wait_for("the beginning", || {
        status().is_some_and(|m| m.phase == MediaPhase::Playing && m.position_ms < 1500)
    });
    // Levels show that there is sound again.
    wait_for("sound", || {
        let levels = engine.levels();
        levels
            .sources
            .iter()
            .any(|s| s.source == id && s.channels.iter().any(|c| c.peak > -20.0))
    });
}

#[test]
fn scenes_switch_with_transitions() {
    let mut collection = SceneCollection::new("Test");
    let first = collection.current_scene.clone();
    collection
        .add_source(&first, "Red", color(RED), Transform::default())
        .unwrap();
    let second = collection.add_scene("Second").unwrap();
    collection
        .add_source(&second, "Blue", color(BLUE), Transform::default())
        .unwrap();
    let engine = start(&collection);
    wait_for("red", || middle(&engine) == [255, 0, 0]);
    assert_eq!(engine.status().graphics.scene, Some(first.clone()));

    let fade = |ms| TransitionSettings {
        kind: TransitionKind::Fade,
        duration_ms: ms,
        ..Default::default()
    };
    engine.switch_scene(second.clone(), fade(1200));
    let mut mixed = false;
    let mut last = 0;
    wait_for("blue", || {
        let [r, _, b] = middle(&engine);
        assert!(b >= last, "the transition goes backwards");
        last = b;
        mixed |= (40..215).contains(&r) && (40..215).contains(&b);
        [r, b] == [0, 255]
    });
    assert!(mixed, "there was no mixed picture");
    wait_for("the end of the transition", || {
        !engine.status().graphics.in_transition
    });

    engine.switch_scene(first.clone(), fade(0));
    wait_for("red again", || middle(&engine) == [255, 0, 0]);
    // Unknown scenes are ignored, and a deleted scene is replaced.
    engine.switch_scene(SceneId::new(), fade(0));
    assert_eq!(middle(&engine), [255, 0, 0]);
    collection.current_scene = second;
    collection.remove_scene(&first).unwrap();
    engine.set_collection(Arc::new(collection));
    wait_for("the remaining scene", || middle(&engine) == [0, 0, 255]);
}

#[test]
fn a_missing_file_is_reported_and_picked_up_later() {
    let (_dir, path) = temp("later.png");
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let kind = SourceKind::Image(ImageSettings {
        path: path.display().to_string(),
    });
    let (id, _) = collection
        .add_source(&scene, "Image", kind, Transform::default())
        .unwrap();
    let engine = start(&collection);
    wait_for("the error", || {
        matches!(
            state(&engine, &id),
            Some(SourceState {
                status: InputStatus::Failed { .. },
                ..
            })
        )
    });
    assert_eq!(middle(&engine), [0, 0, 0]);
    // The reason stays visible while the file is looked for again, which happens in between.
    let failed_since = Instant::now();
    while failed_since.elapsed() < Duration::from_millis(2500) {
        let status = state(&engine, &id).unwrap().status;
        assert!(matches!(status, InputStatus::Failed { .. }), "{status:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = image::RgbImage::from_pixel(640, 360, image::Rgb([10, 200, 30]));
    image.save(&path).unwrap();
    wait_for("the image", || middle(&engine) == [10, 200, 30]);
    wait_for("the status", || {
        state(&engine, &id).unwrap().status == InputStatus::Live
    });
}

#[test]
fn text_changes_immediately_and_hidden_sources_stop() {
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let text = |t: &str| {
        SourceKind::Text(TextSettings {
            text: t.into(),
            size: 80.0,
            ..Default::default()
        })
    };
    let (id, item) = collection
        .add_source(&scene, "Title", text("I"), Transform::default())
        .unwrap();
    let engine = start(&collection);
    let width = |engine: &Engine| {
        state(engine, &id)
            .and_then(|s| s.size)
            .map_or(0, |s| s.width)
    };
    wait_for("the text", || width(&engine) > 0);
    let narrow = width(&engine);
    collection
        .update_source(&id, text("A much longer title"))
        .unwrap();
    engine.set_collection(Arc::new(collection.clone()));
    wait_for("the longer text", || width(&engine) > narrow * 5);

    collection.item_mut(&scene, &item).unwrap().visible = false;
    engine.set_collection(Arc::new(collection.clone()));
    wait_for("the source to stop", || state(&engine, &id).is_none());
    collection.remove_item(&scene, &item).unwrap();
    engine.set_collection(Arc::new(collection));
    assert_eq!(middle(&engine), [0, 0, 0]);
}

#[test]
fn recordings_keep_running_while_everything_changes() {
    let (dir, clip) = temp("clip.mp4");
    write_clip(&clip, 60);
    let mut collection = SceneCollection::new("Test");
    let first = collection.current_scene.clone();
    collection
        .add_source(&first, "Red", color(RED), Transform::default())
        .unwrap();
    let second = collection.add_scene("Second").unwrap();
    collection
        .add_source(&second, "Clip", media(&clip, true), Transform::default())
        .unwrap();
    let engine = start(&collection);
    let paths = [dir.path().join("a.mkv"), dir.path().join("b.mkv")];
    let a = record(&engine, &paths[0], &[0, 1]);
    let b = record(&engine, &paths[1], &[]);
    let begin = Instant::now();
    for n in 0..24 {
        let scene = if n % 2 == 0 { &second } else { &first };
        let kind = if n % 3 == 0 {
            TransitionKind::SlideLeft
        } else {
            TransitionKind::Fade
        };
        let transition = TransitionSettings {
            kind,
            duration_ms: 90,
            ..Default::default()
        };
        engine.switch_scene(scene.clone(), transition);
        let blink = Rgba {
            r: 255,
            g: n * 10,
            b: 0,
            a: 255,
        };
        let id = collection.sources[0].id.clone();
        collection.update_source(&id, color(blink)).unwrap();
        engine.set_collection(Arc::new(collection.clone()));
        std::thread::sleep(Duration::from_millis(100));
    }
    let elapsed = begin.elapsed().as_millis() as i64;
    a.stop();
    b.stop();
    complete(&a);
    complete(&b);
    for (path, tracks) in paths.iter().zip([2, 0]) {
        let info = probe(path).unwrap();
        assert_eq!(info.audio_streams().count(), tracks);
        let found = analyse(path);
        let length = found.frames as i64 * 1000 / 30;
        assert!(
            (length - elapsed).abs() < 500,
            "{length} ms recorded in {elapsed} ms"
        );
    }
}

#[test]
fn many_short_recordings_in_a_row_work() {
    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    collection
        .add_source(&scene, "Red", color(RED), Transform::default())
        .unwrap();
    let engine = start(&collection);
    let (dir, _) = temp("");
    for n in 0..10 {
        let path = dir.path().join(format!("{n}.mkv"));
        let output = record(&engine, &path, &[0]);
        wait_for("some frames", || output.status().frames >= 3);
        complete(&output);
        assert_eq!(analyse_frames(&path), output.status().frames);
    }
    assert!(!engine.is_busy());
    // The settings can be changed again.
    let video = VideoSettings {
        base: Size::new(320, 180),
        output: Size::new(320, 180),
        ..Default::default()
    };
    engine.set_video(&video).unwrap();
    wait_for("the new canvas", || {
        engine.screenshot().is_ok_and(|s| s.size == video.base)
    });
}

fn analyse_frames(path: &Path) -> u64 {
    let options = recadra_ffmpeg::MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder =
        recadra_ffmpeg::MediaDecoder::open(path, options, recadra_ffmpeg::Interrupt::new())
            .unwrap();
    let mut frames = 0;
    loop {
        match decoder.next().unwrap() {
            recadra_ffmpeg::Decoded::Video { .. } => frames += 1,
            recadra_ffmpeg::Decoded::Audio { .. } => {}
            recadra_ffmpeg::Decoded::End => return frames,
        }
    }
}
