//! Records with software encoders and plays the files back.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use recadra_core::{Error, ErrorKind, FrameRate, Result, Size, Timestamp};
use recadra_encoding::*;
use recadra_ffmpeg::{Decoded, Interrupt, MediaDecoder, MediaDecoderOptions, Packet, probe};
use recadra_project::profile::{AudioCodec, Container};

const FPS: FrameRate = FrameRate::whole(30);

#[test]
fn pauses_are_cut_out_and_sound_stays_in_sync() {
    setup();
    let (_dir, path) = temp("clip.mkv");
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(&path, Container::Mkv),
    )
    .unwrap();
    // Nothing is recorded before the beginning.
    session.begin(clip.origin, FPS, 10);
    for tick in 0..199 {
        match tick {
            73 => session.pause(tick),
            115 => session.resume(tick),
            _ => {}
        }
        assert_eq!(session.status(tick).paused, (73..115).contains(&tick));
        clip.play(&session, tick);
    }
    let status = session.status(199);
    assert_eq!(status.duration_ms, (63 + 84) * 1000 / 30);
    clip.stop(&session, 199);
    finish(&session);
    // On a busy computer, the end can be known before the engine has counted up to it.
    assert_eq!(session.status(190).duration_ms, (63 + 84) * 1000 / 30);

    let info = probe(&path).unwrap();
    let titles: Vec<_> = info.audio_streams().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Main", "Quiet"]);
    let found = analyse(&path);
    assert_eq!(found.frames, 63 + 84);
    // Ticks 20, 40, 60, then 120, 140, 160 and 180, which follow after the cut.
    let expected = [10, 30, 50, 68, 88, 108, 128].map(|f| f as f64 * 1000.0 / 30.0);
    for (flash, want) in found.flashes.iter().zip(expected) {
        assert!((flash - want).abs() < 1.5, "{found:?}");
    }
    assert_in_sync(&found, 2.0);
    assert!(
        (found.sound_ms - 147_000.0 / 30.0).abs() < 60.0,
        "{found:?}"
    );
    assert!(
        (0.6..0.8).contains(&found.peak),
        "the first track plays by default: {found:?}"
    );
    assert!(found.chroma.0.abs_diff(100) < 4 && found.chroma.1.abs_diff(160) < 4);
}

/// A busy computer may render the first picture too late. Picture and sound have to begin
/// together anyway, because many programs for editing do not expect anything else.
#[test]
fn a_late_first_picture_covers_the_beginning() {
    setup();
    let (_dir, path) = temp("clip.mkv");
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(&path, Container::Mkv),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 10);
    (17..70).for_each(|tick| clip.play(&session, tick));
    clip.stop(&session, 70);
    finish(&session);
    assert_eq!(session.status(70).frames, 60);
    let found = analyse(&path);
    assert_eq!(found.frames, 60);
    assert_in_sync(&found, 2.0);

    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(&path, options, Interrupt::new()).unwrap();
    let first = loop {
        if let Decoded::Video { pts_ns, .. } = decoder.next().unwrap() {
            break pts_ns;
        }
    };
    assert_eq!(first, 0);
}

#[test]
fn all_containers_and_sound_formats_are_playable() {
    setup();
    let fps = FrameRate::new(60_000, 1001);
    let combinations = [
        (Container::Mkv, AudioCodec::Opus, 48_000),
        (Container::Mkv, AudioCodec::Flac, 44_100),
        (Container::Mkv, AudioCodec::Pcm, 48_000),
        (Container::Mp4, AudioCodec::Aac, 44_100),
        (Container::Mp4, AudioCodec::Opus, 48_000),
        (Container::Mp4, AudioCodec::Flac, 48_000),
        (Container::Mov, AudioCodec::Aac, 48_000),
        (Container::Mov, AudioCodec::Pcm, 48_000),
    ];
    std::thread::scope(|scope| {
        for (container, codec, rate) in combinations {
            scope.spawn(move || {
                let (_dir, path) = temp(&format!("clip.{}", container.extension()));
                let (mut clip, blocks) = Clip::new(fps, SIZE);
                let session = open(
                    video_config(&["libopenh264"], fps, SIZE),
                    Some(audio_config(codec, rate, blocks)),
                    file_sink(&path, container),
                )
                .unwrap();
                session.begin(clip.origin, fps, 5);
                (5..125).for_each(|tick| clip.play(&session, tick));
                clip.stop(&session, 125);
                finish(&session);
                let found = analyse(&path);
                assert_eq!(found.frames, 120, "{container:?} {codec:?}");
                assert_eq!(found.flashes.len(), 6);
                assert_in_sync(&found, 2.5);
                let streams = probe(&path).unwrap().audio_streams().count();
                assert_eq!(streams, 2, "{container:?} {codec:?}");
            });
        }
    });
}

#[test]
fn a_missing_encoder_is_replaced_by_the_next() {
    setup();
    let (_dir, path) = temp("clip.mkv");
    let mut video = video_config(&["h264_nvenc", "libopenh264"], FPS, SIZE);
    // No graphics card has this number, so opening fails on every computer.
    video.candidates[0]
        .options
        .push(("gpu".into(), "77".into()));
    let (mut clip, _) = Clip::new(FPS, SIZE);
    let session = open(video, None, file_sink(&path, Container::Mkv)).unwrap();
    assert_eq!(session.status(0).encoder, "libopenh264");
    session.begin(clip.origin, FPS, 0);
    (0..15).for_each(|tick| clip.picture_only(&session, tick));
    session.stop(15);
    finish(&session);
    assert_eq!(analyse(&path).frames, 15);
}

#[test]
fn a_file_copied_during_recording_can_be_repaired() {
    setup();
    for container in [Container::Mkv, Container::Mp4] {
        let (dir, path) = temp(&format!("live.{}", container.extension()));
        let (mut clip, blocks) = Clip::new(FPS, SIZE);
        let session = open(
            video_config(&["libopenh264"], FPS, SIZE),
            Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
            file_sink(&path, container),
        )
        .unwrap();
        session.begin(clip.origin, FPS, 0);
        (0..240).for_each(|tick| clip.play(&session, tick));
        let broken = dir.path().join(format!("broken.{}", container.extension()));
        copy_with(&path, &broken, 180);
        let before = std::fs::metadata(&broken).unwrap().len();

        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        let job = repair_recording(&broken, move |_| flag.store(true, Ordering::Release)).unwrap();
        while !ended.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let JobState::Done { path: repaired } = job.state() else {
            panic!("{:?}", job.state())
        };
        assert!(repaired.contains("broken (repaired)."));
        let found = analyse(repaired.as_ref());
        assert!(
            found.frames >= 180,
            "{container:?}: {} of 240 frames",
            found.frames
        );
        assert_in_sync(
            &Found {
                beeps: found.beeps[..found.flashes.len()].to_vec(),
                ..found
            },
            2.0,
        );
        assert_eq!(
            std::fs::metadata(&broken).unwrap().len(),
            before,
            "the original changed"
        );

        clip.stop(&session, 240);
        finish(&session);
        assert_eq!(analyse(&path).frames, 240);
    }
}

#[test]
fn mkv_is_converted_to_mp4_without_encoding() {
    setup();
    let (_dir, path) = temp("take.mkv");
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(&path, Container::Mkv),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    (0..90).for_each(|tick| clip.play(&session, tick));
    clip.stop(&session, 90);
    finish(&session);

    let (tx, rx) = crossbeam_channel::bounded(1);
    let send = move |s: &JobState| tx.send(s.clone()).unwrap();
    remux_recording(&path, Container::Mp4, send.clone()).unwrap();
    let JobState::Done { path: mp4 } = rx.recv_timeout(Duration::from_secs(30)).unwrap() else {
        panic!("not converted")
    };
    assert!(mp4.ends_with("take.mp4"));
    let found = analyse(mp4.as_ref());
    assert_eq!(found.frames, 90);
    assert_in_sync(&found, 2.0);
    // A second conversion gets a name of its own.
    remux_recording(&path, Container::Mp4, send).unwrap();
    let JobState::Done { path: again } = rx.recv_timeout(Duration::from_secs(30)).unwrap() else {
        panic!("not converted")
    };
    assert!(again.ends_with("take (2).mp4"));
}

#[test]
fn a_full_disk_stops_before_and_during_recording() {
    setup();
    let (_dir, path) = temp("full.mkv");
    let sink = FileSink::new(FileSinkConfig {
        path: path.clone(),
        container: Container::Mkv,
        limits: DiskLimits {
            warn_mb: u64::MAX >> 20,
            stop_mb: u64::MAX >> 20,
        },
    });
    let error = open(video_config(&["libopenh264"], FPS, SIZE), None, sink)
        .err()
        .unwrap();
    assert_eq!(error.kind, ErrorKind::DiskFull);
    assert!(!path.exists(), "no empty file is left behind");
}

/// Fails after a number of packets, like a drive that is unplugged.
struct Failing {
    left: usize,
    finished: Arc<AtomicUsize>,
}

impl PacketSink for Failing {
    fn start(&mut self, streams: Vec<StreamInfo>, _: Arc<AtomicBool>) -> Result<()> {
        assert!(streams[0].params.is_video());
        Ok(())
    }

    fn write(&mut self, _: Packet, _: usize) -> Result<()> {
        if self.left == 0 {
            return Err(Error::new(ErrorKind::Io, "The drive is gone."));
        }
        self.left -= 1;
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        self.finished.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
fn write_errors_end_the_output_and_are_reported() {
    setup();
    let finished = Arc::new(AtomicUsize::new(0));
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let (tx, rx) = crossbeam_channel::bounded(1);
    let session = Session::open(
        SessionConfig {
            name: "test",
            video: video_config(&["libopenh264"], FPS, SIZE),
            audio: Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        },
        Box::new(Failing {
            left: 50,
            finished: finished.clone(),
        }),
        move |outcome| tx.send(outcome.clone()).unwrap(),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    let mut tick = 0;
    while session.outcome().is_none() {
        clip.picture_only(&session, tick);
        clip.try_sound_until(clip.origin.as_ns() + FPS.frame_time_ns(tick as i64));
        tick += 1;
        assert!(tick < 5_000, "the error was not noticed");
        std::thread::sleep(Duration::from_millis(1));
    }
    let Outcome::Failed(error) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("reported as complete")
    };
    assert_eq!(error.message, "The drive is gone.");
    assert_eq!(finished.load(Ordering::Relaxed), 1);
    // Further calls are harmless.
    session.push(clip.any_picture(), tick);
    session.stop(tick);
    assert!(matches!(
        session.wait(Duration::ZERO),
        Some(Outcome::Failed(_))
    ));
}

/// Takes a while for every packet.
struct Slow(Arc<AtomicBool>);

impl PacketSink for Slow {
    fn start(&mut self, _: Vec<StreamInfo>, _: Arc<AtomicBool>) -> Result<()> {
        Ok(())
    }

    fn write(&mut self, _: Packet, _: usize) -> Result<()> {
        while self.0.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn a_disk_that_hangs_for_seconds_loses_no_frames() {
    setup();
    let hang = Arc::new(AtomicBool::new(true));
    let (mut clip, _) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        None,
        Slow(hang.clone()),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    // Ten seconds of video while nothing can be written.
    (0..300).for_each(|tick| clip.picture_only(&session, tick));
    session.stop(300);
    assert!(
        session.wait(Duration::from_millis(100)).is_none(),
        "it cannot be finished yet"
    );
    hang.store(false, Ordering::Release);
    finish(&session);
    let status = session.status(300);
    assert_eq!((status.frames, status.dropped), (300, 0));
}

#[test]
fn an_overloaded_encoder_drops_frames_without_blocking() {
    setup();
    let (_dir, path) = temp("slow.mkv");
    let mut video = video_config(&["libopenh264"], FPS, SIZE);
    // Far more work than can be done in the time below.
    let size = Size::new(1920, 1080);
    video.candidates[0].size = size;
    let session = open(video, None, file_sink(&path, Container::Mkv)).unwrap();
    session.begin(Timestamp(0), FPS, 0);
    let picture = picture(90, size);
    let start = Instant::now();
    let mut accepted = 0;
    for tick in 0..400 {
        accepted += session.push(picture.share().unwrap(), tick) as u64;
    }
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "pushing must not block"
    );
    session.stop(400);
    finish(&session);
    let status = session.status(400);
    assert!(status.dropped > 100, "{status:?}");
    assert_eq!(accepted + status.dropped, 400);
    // Copies can stand in for lost pictures as soon as there is time for them.
    assert!((accepted..=400).contains(&status.frames), "{status:?}");
    // The gaps are part of the timing, so the length is still right.
    let info = probe(&path).unwrap();
    assert!(info.duration_ms < 13_500, "{info:?}");
}

/// Remembers the streams of all packets in the order in which they arrive.
#[derive(Clone, Default)]
struct Order(Arc<Mutex<Vec<usize>>>);

impl PacketSink for Order {
    fn start(&mut self, _: Vec<StreamInfo>, _: Arc<AtomicBool>) -> Result<()> {
        Ok(())
    }

    fn write(&mut self, _: Packet, stream: usize) -> Result<()> {
        self.0.lock().unwrap().push(stream);
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Sound that waits for more than two seconds is lost. Pictures always wait when a computer is
/// too slow for them, but it has time for the sound.
fn check_sound_first(ticks: impl Iterator<Item = u64>) {
    setup();
    let size = Size::new(3840, 2160);
    let (mut clip, blocks) = Clip::new(FPS, size);
    let order = Order::default();
    let session = open(
        video_config(&["libopenh264"], FPS, size),
        Some(audio_config(AudioCodec::Pcm, 48_000, blocks)),
        order.clone(),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    for tick in ticks {
        assert!(session.push(clip.any_picture(), tick));
    }
    clip.stop(&session, 30);
    // All of the sound is there. Only a picture that has already begun may come first.
    let begun = session.status(30).frames as usize + 1;
    finish(&session);

    let order = order.0.lock().unwrap();
    let pictures = (0..order.len()).filter(|n| order[*n] == 0);
    // Usually the second one. On a very busy computer, there may be nothing left to see.
    let next = pictures.clone().nth(begun).unwrap_or(order.len());
    let late = order[next..].iter().filter(|stream| **stream > 0).count();
    // The rest of both tracks, which does not fill a packet, is written at the end.
    assert!(late <= 2, "{late} packets of sound waited");
    assert_eq!(pictures.count(), 30);
}

#[test]
fn sound_does_not_wait_for_a_slow_encoder() {
    check_sound_first(0..30);
}

#[test]
fn sound_does_not_wait_for_copies() {
    check_sound_first([0, 29].into_iter());
}

/// Copies for missing pictures give files a constant frame rate. An encoder that is behind has
/// more important things to do.
#[test]
fn missing_pictures_are_copied_while_no_others_wait() {
    setup();
    let size = Size::new(1920, 1080);
    let (clip, _) = Clip::new(FPS, size);
    let session = open(
        video_config(&["libopenh264"], FPS, size),
        None,
        Order::default(),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    for n in 0..30 {
        assert!(session.push(clip.any_picture(), n * 4));
    }
    session.stop(120);
    finish(&session);
    let status = session.status(120);
    // Three copies after each picture, but only when fewer than half of the queue is taken.
    assert!((78..120).contains(&status.frames), "{status:?}");
    assert_eq!(status.dropped, 0);
}

#[test]
fn missing_sound_at_the_end_is_replaced_by_silence() {
    setup();
    let (_dir, path) = temp("silent.mkv");
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Pcm, 48_000, blocks)),
        file_sink(&path, Container::Mkv),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    (0..30).for_each(|tick| clip.play(&session, tick));
    // The mixer stops, for example because the application is closing.
    let (mut other, _unused) = Clip::new(FPS, SIZE);
    std::mem::swap(&mut clip, &mut other);
    drop(other);
    (30..90).for_each(|tick| clip.picture_only(&session, tick));
    session.stop(90);
    finish(&session);
    let found = analyse(&path);
    assert_eq!(found.frames, 90);
    assert!((found.sound_ms - 3000.0).abs() < 25.0, "{found:?}");
}

#[test]
fn starting_and_stopping_many_times_works() {
    setup();
    let (dir, _) = temp("");
    for n in 0..12u64 {
        let path = dir.path().join(format!("{n}.mkv"));
        let (mut clip, blocks) = Clip::new(FPS, SIZE);
        let session = open(
            video_config(&["libopenh264"], FPS, SIZE),
            Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
            file_sink(&path, Container::Mkv),
        )
        .unwrap();
        if n % 4 == 3 {
            // Cancelled before it began.
            drop(session);
            continue;
        }
        session.begin(clip.origin, FPS, 0);
        (0..n * 3).for_each(|tick| clip.play(&session, tick));
        if n % 4 == 2 {
            // Dropped without stopping, as when the engine ends unexpectedly.
            drop(session);
            let start = Instant::now();
            while probe(&path).map_or(true, |i| i.duration_ms == 0) {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "the file is not finalized"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            continue;
        }
        clip.stop(&session, n * 3);
        finish(&session);
        assert_eq!(analyse_frames(&path), n as usize * 3);
    }
}

fn analyse_frames(path: &std::path::Path) -> usize {
    match probe(path) {
        Ok(info) if info.duration_ms > 0 => analyse(path).frames,
        _ => 0,
    }
}

/// Copies a file that is still being written once it contains this many pictures. A crash or a
/// power failure leaves the same behind: what is on the disk without what waits in memory.
fn copy_with(path: &Path, copy: &Path, frames: usize) {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        std::fs::copy(path, copy).unwrap();
        let found = probe(copy).map_or(0, |_| analyse(copy).frames);
        if found >= frames {
            return;
        }
        let size = std::fs::metadata(copy).unwrap().len();
        assert!(
            Instant::now() < end,
            "{}: only {found} pictures and {size} bytes were written",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_sudden_end_costs_little_more_than_a_second() {
    setup();
    for container in [Container::Mkv, Container::Mp4, Container::Mov] {
        let (dir, path) = temp("clip");
        let (mut clip, blocks) = Clip::new(FPS, SIZE);
        let mut video = video_config(&["libopenh264"], FPS, SIZE);
        // The worst case: a still picture needs hardly any data, and keyframes are rare.
        video.candidates.iter_mut().for_each(|p| p.gop = 300);
        let audio = audio_config(AudioCodec::Aac, 48_000, blocks);
        let session = open(video, Some(audio), file_sink(&path, container)).unwrap();
        session.begin(clip.origin, FPS, 0);
        for tick in 0..150 {
            clip.sound_until(clip.origin.as_ns() + FPS.frame_time_ns(tick as i64));
            while session.status(tick).queue > 20 {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(session.push(clip.any_picture(), tick));
        }
        // Five seconds were recorded, so more than three and a half have to be there.
        copy_with(&path, &dir.path().join("copy"), 110);
        clip.stop(&session, 150);
        finish(&session);
        assert_eq!(analyse(&path).frames, 150, "{container:?}");
    }
}
