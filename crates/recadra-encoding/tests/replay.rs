//! Keeps the last seconds in memory and plays the saved files back.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use recadra_core::{ErrorKind, FrameRate, Size};
use recadra_encoding::*;
use recadra_ffmpeg::{Decoded, Interrupt, MediaDecoder, MediaDecoderOptions};
use recadra_project::profile::{AudioCodec, Container};

const FPS: FrameRate = FrameRate::whole(30);
const PLENTY: usize = 200 << 20;

fn pictures(content: ReplayContent) -> usize {
    (content.length.as_secs_f64() * FPS.as_f64()).round() as usize
}

/// A replay begins with the last keyframe that leaves enough time. With the default settings
/// there is one at least every two seconds.
fn assert_length(content: ReplayContent, seconds: usize) {
    let frames = pictures(content);
    assert!(
        (seconds * 30..(seconds + 2) * 30).contains(&frames),
        "{frames} pictures for {seconds} s"
    );
}

fn buffer(seconds: u64, bytes: usize) -> Arc<ReplayBuffer> {
    ReplayBuffer::new(ReplayLimits {
        length: Duration::from_secs(seconds),
        bytes,
    })
}

fn target(path: &Path, container: Container) -> FileSinkConfig {
    FileSinkConfig {
        path: path.into(),
        container,
        limits: DiskLimits {
            warn_mb: 1,
            stop_mb: 0,
        },
    }
}

fn start(
    encoder: &str,
    size: Size,
    codec: AudioCodec,
    replay: &Arc<ReplayBuffer>,
) -> (Clip, Session) {
    let (clip, blocks) = Clip::new(FPS, size);
    let session = open(
        video_config(&[encoder], FPS, size),
        Some(audio_config(codec, 48_000, blocks)),
        replay.sink(),
    )
    .unwrap();
    (clip, session)
}

/// Waits until everything that was played has arrived in the memory.
fn settle(session: &Session, replay: &ReplayBuffer) {
    let mut last = (ReplayContent::default(), 0);
    wait_for("the encoder", || {
        std::thread::sleep(Duration::from_millis(150));
        let now = (replay.content(), session.status(0).frames);
        std::mem::replace(&mut last, now) == now
    });
}

/// Time of the first picture and the first sound in milliseconds.
fn beginning(path: &Path) -> (f64, f64) {
    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(path, options, Interrupt::new()).unwrap();
    let (mut video, mut audio) = (None, None);
    loop {
        match decoder.next().unwrap() {
            Decoded::Video { pts_ns, .. } => {
                video.get_or_insert(pts_ns as f64 / 1e6);
            }
            Decoded::Audio { pts_ns, .. } => {
                audio.get_or_insert(pts_ns as f64 / 1e6);
            }
            Decoded::End => break,
        }
        if let (Some(video), Some(audio)) = (video, audio) {
            return (video, audio);
        }
    }
    panic!("something is missing: {video:?} {audio:?}");
}

/// Compares flashes and beeps. The sound begins with a complete packet, which can be up to
/// 0.1 seconds late, and AAC fades it in. At the end, a few packets of sound can be missing
/// that were still on their way.
fn assert_saved_in_sync(mut found: Found, tolerance_ms: f64) {
    found.flashes.retain(|t| *t > 100.0);
    found.beeps.retain(|t| *t > 100.0);
    let (flashes, beeps) = (found.flashes.len(), found.beeps.len());
    assert!(flashes.abs_diff(beeps) <= 1, "{found:?}");
    found.flashes.truncate(beeps);
    found.beeps.truncate(flashes);
    assert_in_sync(&found, tolerance_ms);
}

#[test]
fn the_last_seconds_are_saved_while_everything_goes_on() {
    setup();
    let (dir, first) = temp("first.mkv");
    let replay = buffer(3, PLENTY);
    let nothing = replay.save(target(&first, Container::Mkv)).unwrap_err();
    assert_eq!(nothing.kind, ErrorKind::InvalidState);
    assert!(!first.exists());

    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &replay);
    session.begin(clip.origin, FPS, 0);
    (0..315).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    let content = replay.content();
    assert_length(content, 3);
    let saved = replay.save(target(&first, Container::Mkv)).unwrap();
    assert_eq!(saved, content.length);

    let found = analyse(&first);
    assert_eq!(found.frames, pictures(content), "{found:?}");
    // The newest pictures are there: the last flash was 15 of them ago.
    let end = found.frames as f64 * 1000.0 / 30.0;
    assert!((end - found.flashes[found.flashes.len() - 1] - 500.0).abs() < 1.0);
    assert_saved_in_sync(found, 2.0);
    let (video, audio) = beginning(&first);
    assert!(video == 0.0 && audio.abs() < 22.0, "{video} {audio}");

    // Saving changes nothing, so the same moment can be part of the next file.
    (315..370).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    let second = dir.path().join("second.mp4");
    replay.save(target(&second, Container::Mp4)).unwrap();
    let found = analyse(&second);
    assert_eq!(found.frames, pictures(replay.content()), "{found:?}");
    assert_saved_in_sync(found, 2.0);

    // Never over another file, and a problem leaves nothing behind.
    let before = std::fs::read(&first).unwrap();
    let taken = replay.save(target(&first, Container::Mkv)).unwrap_err();
    assert_eq!(taken.kind, ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&first).unwrap(), before);
    let full = dir.path().join("full.mkv");
    let mut nowhere = target(&full, Container::Mkv);
    nowhere.limits.stop_mb = u64::MAX >> 20;
    assert_eq!(replay.save(nowhere).unwrap_err().kind, ErrorKind::DiskFull);
    assert!(!full.exists());

    clip.stop(&session, 370);
    finish(&session);
    assert_eq!(replay.content(), ReplayContent::default(), "memory is free");
}

#[test]
fn all_containers_and_sound_formats_can_be_saved() {
    setup();
    let combinations = [
        (Container::Mkv, AudioCodec::Opus),
        (Container::Mkv, AudioCodec::Flac),
        (Container::Mkv, AudioCodec::Pcm),
        (Container::Mp4, AudioCodec::Aac),
        (Container::Mp4, AudioCodec::Opus),
        (Container::Mp4, AudioCodec::Flac),
        (Container::Mov, AudioCodec::Aac),
        (Container::Mov, AudioCodec::Pcm),
    ];
    std::thread::scope(|scope| {
        for (container, codec) in combinations {
            scope.spawn(move || {
                let (_dir, path) = temp(&format!("clip.{}", container.extension()));
                let replay = buffer(2, PLENTY);
                let (mut clip, session) = start("libopenh264", SIZE, codec, &replay);
                session.begin(clip.origin, FPS, 0);
                (0..205).for_each(|tick| clip.play(&session, tick));
                settle(&session, &replay);
                replay.save(target(&path, container)).unwrap();
                assert_length(replay.content(), 2);
                let found = analyse(&path);
                let expected = pictures(replay.content());
                assert_eq!(found.frames, expected, "{container:?} {codec:?}");
                assert_saved_in_sync(found, 2.5);
                let (video, audio) = beginning(&path);
                assert!(
                    video == 0.0 && (-22.0..100.0).contains(&audio),
                    "{container:?} {codec:?}: {video} {audio}"
                );
                let info = recadra_ffmpeg::probe(&path).unwrap();
                let titles: Vec<_> = info.audio_streams().map(|s| s.title.as_str()).collect();
                assert_eq!(titles, ["Main", "Quiet"], "{container:?} {codec:?}");
                clip.stop(&session, 205);
                finish(&session);
            });
        }
    });
}

#[test]
fn the_length_can_change_at_any_time() {
    setup();
    let replay = buffer(6, PLENTY);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &replay);
    session.begin(clip.origin, FPS, 0);
    (0..270).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    let long = replay.content();
    assert_length(long, 6);
    replay.set_length(Duration::from_secs(1));
    let short = replay.content();
    assert_length(short, 1);
    assert!(short.bytes < long.bytes * 2 / 3, "{short:?} {long:?}");
    // From now on, more is kept again.
    replay.set_length(Duration::from_secs(4));
    assert_eq!(replay.content(), short);
    (270..450).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    assert_length(replay.content(), 4);
    clip.stop(&session, 450);
    finish(&session);
}

#[test]
fn the_memory_has_a_limit() {
    setup();
    // Four seconds, measured with the same clip.
    let free = buffer(60, PLENTY);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &free);
    session.begin(clip.origin, FPS, 0);
    (0..120).for_each(|tick| clip.play(&session, tick));
    settle(&session, &free);
    let four_seconds = free.content().bytes;
    clip.stop(&session, 120);
    finish(&session);

    let (_dir, path) = temp("short.mkv");
    let limit = four_seconds * 3 / 2;
    let replay = buffer(60, limit);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &replay);
    session.begin(clip.origin, FPS, 0);
    for tick in 0..400 {
        clip.play(&session, tick);
        assert!(replay.content().bytes <= limit);
    }
    settle(&session, &replay);
    let content = replay.content();
    // It is shorter than wanted and says so.
    assert!((4..8).contains(&content.length.as_secs()), "{content:?}");
    replay.save(target(&path, Container::Mkv)).unwrap();
    let found = analyse(&path);
    assert_eq!(found.frames, pictures(content));
    assert_saved_in_sync(found, 2.0);

    // Not even one group fits. That must neither fail nor use more.
    clip.stop(&session, 400);
    finish(&session);
    let limit = four_seconds / 40;
    let tiny = buffer(60, limit);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &tiny);
    session.begin(clip.origin, FPS, 0);
    for tick in 0..120 {
        clip.play(&session, tick);
        assert!(tiny.content().bytes <= limit);
    }
    clip.stop(&session, 120);
    finish(&session);
}

/// A busy graphics card is late with the pictures, while sound is encoded at once.
#[test]
fn sound_waits_for_its_pictures() {
    setup();
    let (dir, early) = temp("early.mkv");
    let replay = buffer(10, PLENTY);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &replay);
    session.begin(clip.origin, FPS, 0);
    let save = |path: &Path| {
        settle(&session, &replay);
        let length = replay.save(target(path, Container::Mkv)).unwrap();
        let file = recadra_ffmpeg::probe(path).unwrap().duration_ms;
        // Sound ends with a complete packet.
        let more = file as i64 - length.as_millis() as i64;
        assert!((-1..50).contains(&more), "{file} ms, {length:?}");
        analyse(path)
    };
    (0..100).for_each(|tick| clip.play(&session, tick));
    clip.sound_until(clip.origin.as_ns() + FPS.frame_time_ns(150));
    assert_eq!(save(&early).frames, 100);
    // Nothing was forgotten.
    (100..150).for_each(|tick| clip.picture_only(&session, tick));
    let found = save(&dir.path().join("complete.mkv"));
    assert_eq!(found.frames, 150);
    assert_saved_in_sync(found, 2.0);
    clip.stop(&session, 150);
    finish(&session);
}

/// For example because the computer slept. What was before is not from the last seconds.
#[test]
fn a_long_gap_starts_from_the_beginning() {
    setup();
    let (_dir, path) = temp("clip.mkv");
    let replay = buffer(3, PLENTY);
    let (mut clip, session) = start("libopenh264", SIZE, AudioCodec::Aac, &replay);
    session.begin(clip.origin, FPS, 0);
    (0..100).for_each(|tick| clip.play(&session, tick));
    (700..750).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    let length = replay.content().length;
    assert!(length < Duration::from_secs(2), "{length:?}");
    (750..780).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    replay.save(target(&path, Container::Mkv)).unwrap();
    let found = analyse(&path);
    // The next keyframe was requested, so it came much earlier than after two seconds.
    assert!((40..=80).contains(&found.frames), "{found:?}");
    assert_saved_in_sync(found, 2.0);
    clip.stop(&session, 780);
    finish(&session);
}

/// With pictures that refer to later ones.
fn hardware(encoder: &str) {
    setup();
    let size = Size::new(1920, 1080);
    let (_dir, path) = temp(&format!("{encoder}.mp4"));
    let replay = buffer(3, PLENTY);
    let (mut clip, session) = start(encoder, size, AudioCodec::Aac, &replay);
    assert_eq!(session.status(0).encoder, encoder);
    session.begin(clip.origin, FPS, 0);
    (0..700).for_each(|tick| clip.play(&session, tick));
    settle(&session, &replay);
    let content = replay.content();
    println!("{encoder}: {content:?}");
    assert_length(content, 3);
    replay.save(target(&path, Container::Mp4)).unwrap();
    let found = analyse(&path);
    // Pictures between the newest ones can still be missing.
    assert!(
        pictures(content).abs_diff(found.frames) <= 4,
        "{content:?} {found:?}"
    );
    assert!(found.flashes[0] < 700.0, "{found:?}");
    assert_saved_in_sync(found, 2.0);
    clip.stop(&session, 700);
    finish(&session);
}

#[test]
#[ignore = "hardware: NVIDIA graphics card"]
fn replays_of_nvenc() {
    ["h264_nvenc", "hevc_nvenc"].into_iter().for_each(hardware);
}

#[test]
#[ignore = "hardware: Intel or AMD graphics"]
fn replays_of_qsv() {
    ["h264_qsv", "hevc_qsv"].into_iter().for_each(hardware);
}
