//! Cuts clips out of recordings and looks at the pictures and the sound in them.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use crossbeam_channel::{Receiver, unbounded};
use recadra_core::{FrameRate, Result, Size, Timestamp};
use recadra_encoding::*;
use recadra_ffmpeg::*;
use recadra_project::profile::{AudioCodec, Container};

const FPS: FrameRate = FrameRate::whole(30);
const TALL: Size = Size::new(1080, 1920);

fn reports() -> Vec<EncoderReport> {
    detect(None, "", |info| match info.id {
        "libopenh264" => EncoderState::Available { fps: 300 },
        _ => EncoderState::NotIncluded,
    })
}

/// Eight seconds with a flash and a beep every two thirds of a second.
fn recording(path: &Path, container: Container) {
    setup();
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(path, container),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    (0..240).for_each(|tick| clip.play(&session, tick));
    clip.stop(&session, 240);
    finish(&session);
}

fn settings(start_ms: u64, end_ms: u64, picture: ClipPicture) -> ClipSettings {
    ClipSettings {
        start_ms,
        end_ms,
        picture,
        track: Some(0),
    }
}

fn try_start(source: &Path, settings: &ClipSettings) -> Result<(Job, Receiver<JobState>)> {
    let (tx, rx) = unbounded();
    let job = create_clip(source, settings, &reports(), move |end| {
        let _ = tx.send(end.clone());
    })?;
    Ok((job, rx))
}

fn start(source: &Path, settings: &ClipSettings) -> (Job, Receiver<JobState>) {
    try_start(source, settings).unwrap()
}

fn ended(ends: &Receiver<JobState>) -> JobState {
    ends.recv_timeout(Duration::from_secs(100))
        .expect("the clip is never complete")
}

fn clip(source: &Path, settings: &ClipSettings) -> PathBuf {
    let (_job, ends) = start(source, settings);
    match ended(&ends) {
        JobState::Done { path } => path.into(),
        other => panic!("{other:?}"),
    }
}

fn near(found: &[f64], expected: &[f64], tolerance: f64) {
    assert!(
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(f, e)| (f - e).abs() <= tolerance),
        "{found:?} instead of {expected:?}"
    );
}

#[test]
fn a_clip_has_exactly_the_chosen_part() {
    for container in [Container::Mkv, Container::Mp4] {
        let (_dir, source) = temp(&format!("game.{}", container.extension()));
        recording(&source, container);
        let before = std::fs::read(&source).unwrap();
        // Between two keyframes.
        let path = clip(&source, &settings(1500, 4500, ClipPicture::Original));
        assert_eq!(path.file_name().unwrap(), "game (clip).mp4");
        let found = analyse(&path);
        println!("{found:?}");
        assert_eq!(found.frames, 90);
        near(&found.flashes, &[500.0, 1166.7, 1833.3, 2500.0], 1.0);
        assert_in_sync(&found, 6.0);
        assert!((found.sound_ms - 3000.0).abs() < 25.0, "{}", found.sound_ms);
        assert!(found.chroma.0.abs_diff(100) < 4 && found.chroma.1.abs_diff(160) < 4);
        let info = probe(&path).unwrap();
        let video = info.video().unwrap();
        assert_eq!((video.width, video.height, video.fps), (640, 360, 30.0));
        assert_eq!(info.audio_streams().count(), 1);
        // The recording is never changed, and a second clip gets a name of its own.
        assert_eq!(std::fs::read(&source).unwrap(), before);
        let second = clip(&source, &settings(0, 1000, ClipPicture::Original));
        assert_eq!(second.file_name().unwrap(), "game (clip) (2).mp4");
        let found = analyse(&second);
        assert_eq!(found.frames, 30);
        near(&found.flashes, &[0.0, 666.7], 1.0);
        assert_in_sync(&found, 6.0);
    }
}

#[test]
fn the_sound_of_a_clip_can_be_chosen() {
    let (_dir, source) = temp("game.mkv");
    recording(&source, Container::Mkv);
    let mut wanted = settings(1000, 3000, ClipPicture::Original);
    let loud = analyse(&clip(&source, &wanted)).peak;
    wanted.track = Some(1);
    let quiet = analyse(&clip(&source, &wanted)).peak;
    assert!(
        (0.4..0.6).contains(&(quiet / loud)),
        "{quiet} and {loud} instead of half"
    );
    wanted.track = None;
    let silent = probe(&clip(&source, &wanted)).unwrap();
    assert_eq!(silent.audio_streams().count(), 0);
    assert!(silent.duration_ms.abs_diff(2000) < 5, "{silent:?}");
}

/// The brightness at a point of the first picture, given in parts of its size.
fn brightness(path: &Path, points: &[(f64, f64)]) -> (Size, Vec<u8>) {
    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder =
        MediaDecoder::open_with(path, options, SoundChoice::None, 0, Interrupt::new()).unwrap();
    let Decoded::Video { frame, .. } = decoder.next().unwrap() else {
        panic!("the clip has no picture");
    };
    let size = frame.size();
    let (stride, luma) = (frame.stride(0), frame.plane(0).unwrap());
    let at = |(x, y): &(f64, f64)| {
        let (x, y) = (x * size.width as f64, y * size.height as f64);
        luma[y as usize * stride + x as usize]
    };
    (size, points.iter().map(at).collect())
}

/// Dark on the left, bright on the right, and something between them in the middle.
fn three_parts(path: &Path) {
    setup();
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        None,
        file_sink(path, Container::Mkv),
    )
    .unwrap();
    let mut picture = picture(0, SIZE);
    let stride = picture.stride(0);
    for row in picture.plane_mut(0).unwrap().chunks_mut(stride) {
        for (x, v) in row.iter_mut().enumerate() {
            *v = [50, 120, 200][(x * 3 / SIZE.width as usize).min(2)];
        }
    }
    session.begin(Timestamp(1_000_000_000), FPS, 0);
    for tick in 0..30 {
        while session.status(tick).queue > 20 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(session.push(picture.share().unwrap(), tick));
    }
    session.stop(30);
    finish(&session);
}

#[test]
fn a_vertical_clip_shows_the_chosen_part() {
    let (_dir, source) = temp("game.mkv");
    three_parts(&source);
    let part = |position| {
        let picture = ClipPicture::VerticalPart { position };
        let mut settings = settings(0, 500, picture);
        settings.track = None;
        let path = clip(&source, &settings);
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("game (vertical)"), "{name}");
        brightness(&path, &[(0.1, 0.1), (0.5, 0.5), (0.9, 0.9)])
    };
    let close = |found: Vec<u8>, expected: u8| {
        assert!(
            found.iter().all(|v| v.abs_diff(expected) < 5),
            "{found:?} instead of {expected}"
        );
    };
    for (position, expected) in [(0.0, 50), (0.5, 120), (1.0, 200)] {
        let (size, found) = part(position);
        assert_eq!(size, TALL);
        close(found, expected);
    }
}

#[test]
fn a_vertical_clip_can_show_the_whole_picture() {
    let (_dir, source) = temp("game.mkv");
    three_parts(&source);
    let mut settings = settings(0, 500, ClipPicture::VerticalWhole);
    settings.track = None;
    let path = clip(&source, &settings);
    let (size, found) = brightness(
        &path,
        &[(0.1, 0.5), (0.5, 0.5), (0.9, 0.5), (0.5, 0.1), (0.5, 0.9)],
    );
    assert_eq!(size, TALL);
    for (found, expected) in found.iter().zip([50, 120, 200]) {
        assert!(
            found.abs_diff(expected) < 5,
            "{found} instead of {expected}"
        );
    }
    // Darker, so that the picture stands out.
    assert!(found[3] < 100 && found[4] < 100, "{found:?}");
    assert!(found[3] > 30 && found[4] > 30, "{found:?}");
}

/// Time of the last keyframe at or before a moment, in milliseconds.
fn keyframe(path: &Path, before_ms: f64) -> f64 {
    let mut reader = PacketReader::open(path).unwrap();
    let mut last = 0.0;
    while let Some(packet) = reader.next_packet().unwrap() {
        let time = packet.pts_ns().unwrap() as f64 / 1e6;
        if packet.stream_index() == 0 && packet.is_key() && time <= before_ms {
            last = time;
        }
    }
    last
}

/// Copies almost three seconds and compares them with the recording.
fn copy_a_part(source: &Path, fps: FrameRate, extra_frames: usize) {
    let path = clip(source, &settings(3000, 5900, ClipPicture::Copy));
    let extension = source.extension().unwrap().to_str().unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(name, format!("game (clip).{extension}"));
    let start = keyframe(source, 3000.0);
    let whole = analyse(source);
    let found = analyse(&path);
    println!("from {start} ms: {found:?}");
    let length = 5900.0 - start;
    let frames = (length * fps.as_f64() / 1000.0).round() as usize;
    assert!(
        (frames..=frames + extra_frames).contains(&found.frames),
        "{} instead of {frames}",
        found.frames
    );
    let within = |times: &[f64], from: f64| -> Vec<f64> {
        let times = times.iter().map(|t| t - start);
        times.filter(|t| (from..length - 1.0).contains(t)).collect()
    };
    near(&found.flashes, &within(&whole.flashes, -1.0), 2.0);
    // The piece of sound that begins before the first picture is left out.
    let late =
        |times: &[f64]| -> Vec<f64> { times.iter().copied().filter(|t| *t > 30.0).collect() };
    near(&late(&found.beeps), &late(&within(&whole.beeps, 0.0)), 2.0);
    let info = probe(&path).unwrap();
    assert_eq!(info.audio_streams().count(), 2, "all tracks are copied");
    // Up to three later pictures belong to it, because others depend on them.
    assert!((info.duration_ms as f64 - length).abs() < 100.0, "{info:?}");
}

#[test]
fn a_part_can_be_copied_without_encoding_it_again() {
    for container in [Container::Mkv, Container::Mp4] {
        let (_dir, source) = temp(&format!("game.{}", container.extension()));
        recording(&source, container);
        copy_a_part(&source, FPS, 0);
    }
}

/// These encoders store pictures in another order than they are shown, and they are the
/// ones that most people record with.
#[test]
#[ignore = "hardware: graphics cards with an encoder for H.264"]
fn clips_of_recordings_from_graphics_cards() {
    setup();
    let fps = FrameRate::whole(60);
    let size = Size::new(1920, 1080);
    let mut tested = 0;
    for encoder in ["h264_nvenc", "h264_qsv", "h264_amf"] {
        let (folder, _) = temp("");
        let state = probe_encoder(find_encoder(encoder).unwrap(), folder.path());
        if !matches!(state, EncoderState::Available { .. }) {
            println!("{encoder}: {state:?}");
            continue;
        }
        for container in [Container::Mkv, Container::Mp4] {
            let (_dir, source) = temp(&format!("game.{}", container.extension()));
            let (mut played, blocks) = Clip::new(fps, size);
            let session = open(
                video_config(&[encoder], fps, size),
                Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
                file_sink(&source, container),
            )
            .unwrap();
            session.begin(played.origin, fps, 0);
            (0..480).for_each(|tick| played.play(&session, tick));
            played.stop(&session, 480);
            finish(&session);
            copy_a_part(&source, fps, 3);
            if container != Container::Mkv {
                continue;
            }

            let reports = detect(None, "", |info| match info.id {
                id if id == encoder => EncoderState::Available { fps: 300 },
                _ => EncoderState::NotIncluded,
            });
            for picture in [
                ClipPicture::Original,
                ClipPicture::VerticalPart { position: 0.5 },
                ClipPicture::VerticalWhole,
            ] {
                let (tx, ends) = unbounded();
                let begin = Instant::now();
                create_clip(
                    &source,
                    &settings(1500, 7500, picture),
                    &reports,
                    move |e| {
                        let _ = tx.send(e.clone());
                    },
                )
                .unwrap();
                let JobState::Done { path } = ended(&ends) else {
                    panic!("{encoder} did not finish the clip");
                };
                let speed = 360.0 / begin.elapsed().as_secs_f64();
                println!("{encoder}, {container:?}, {picture:?}: {speed:.0} pictures per second");
                let found = analyse(Path::new(&path));
                assert_eq!(found.frames, 360);
                assert_in_sync(&found, 6.0);
                assert!(found.flashes.len() >= 17, "{found:?}");
            }
            let begin = Instant::now();
            for at in 0..12 {
                still_picture(&source, at * 600, 90, false).unwrap();
            }
            println!("a small picture in {:?}", begin.elapsed() / 12);
        }
        tested += 1;
    }
    assert!(tested > 0, "no graphics card can encode H.264");
}

#[test]
fn a_clip_can_be_cancelled() {
    let (dir, source) = temp("game.mkv");
    recording(&source, Container::Mkv);
    let (job, ends) = start(&source, &settings(0, 8000, ClipPicture::VerticalWhole));
    wait_for(
        "the first pictures",
        || matches!(job.state(), JobState::Running { progress: Some(p) } if p > 0.02),
    );
    job.cancel();
    assert_eq!(ended(&ends), JobState::Cancelled);
    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|f| f.unwrap().file_name())
        .collect();
    assert_eq!(files, ["game.mkv"], "an incomplete clip is removed");
}

#[test]
fn impossible_clips_are_refused() {
    let (dir, source) = temp("game.mkv");
    recording(&source, Container::Mkv);
    let refuse = |settings: ClipSettings, reason: &str| {
        let found = match try_start(&source, &settings) {
            Err(e) => e.message,
            Ok((_job, ends)) => match ended(&ends) {
                JobState::Failed { reason } => reason,
                other => panic!("{other:?}"),
            },
        };
        assert!(found.contains(reason), "{found}");
    };
    refuse(
        settings(3000, 3000, ClipPicture::Original),
        "after the start",
    );
    refuse(settings(4000, 3000, ClipPicture::Copy), "after the start");
    refuse(settings(9000, 9500, ClipPicture::Original), "after the end");
    let mut other = settings(0, 1000, ClipPicture::Original);
    other.track = Some(4);
    refuse(other, "no track");
    let count = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(count, 1, "nothing is left behind");
}

#[test]
fn a_recording_describes_itself_for_clips() {
    let (_dir, source) = temp("game.mkv");
    recording(&source, Container::Mkv);
    let facts = clip_source(&source).unwrap();
    assert_eq!((facts.size, facts.fps), (SIZE, 30.0));
    assert!(facts.duration_ms.abs_diff(8000) < 40, "{facts:?}");
    assert_eq!(facts.tracks, ["Main", "Quiet"]);

    let still = still_picture(&source, 2010, 90, true).unwrap();
    assert_eq!(still.size, Size::new(160, 90));
    assert_eq!(still.pixels.len(), 160 * 90 * 4);
    let middle = |still: &StillPicture| still.pixels[(45 * 160 + 80) * 4 + 1];
    assert!(middle(&still) > 180, "the flash at two seconds");
    let dark = still_picture(&source, 2100, 90, true).unwrap();
    assert!(middle(&dark) < 80, "{}", middle(&dark));
    // Quick pictures come from the keyframe before.
    let quick = still_picture(&source, 2100, 90, false).unwrap();
    assert!(middle(&quick) > 180);
}
