//! End-to-end tests against the real FFmpeg libraries: files are encoded, read
//! back, and their contents are compared with what went in.
//!
//! Requires `scripts/fetch-ffmpeg.ps1` to have been run.

use std::f32::consts::TAU;
use std::path::Path;

use recadra_core::{ErrorKind, FrameRate, Size};
use recadra_ffmpeg::*;

const SIZE: Size = Size::new(640, 360);
const FPS: FrameRate = FrameRate::whole(30);
const RATE: u32 = 48_000;

fn setup() {
    load(&SearchPaths::default()).expect("run scripts/fetch-ffmpeg.ps1 before the tests");
}

fn video_params(codec: &str) -> VideoEncoderParams {
    VideoEncoderParams {
        codec: codec.into(),
        size: SIZE,
        fps: FPS,
        pixel_format: PixelFormat::Yuv420p,
        color: ColorInfo::default(),
        bit_rate: Some(2_000_000),
        max_rate: None,
        buffer_size: None,
        gop: 30,
        b_frames: None,
        global_quality: None,
        options: vec![],
        global_header: true,
    }
}

/// Brightness steps up once per second, so timing errors show up in the content.
fn luma_at(frame: i64) -> u8 {
    40 + ((frame / 30) * 40) as u8
}

fn picture(frame: i64) -> VideoFrame {
    let mut f = VideoFrame::new(PixelFormat::Yuv420p, SIZE).unwrap();
    f.plane_mut(0).unwrap().fill(luma_at(frame));
    f.plane_mut(1).unwrap().fill(128);
    f.plane_mut(2).unwrap().fill(128);
    f.set_color(ColorInfo::default());
    f.set_pts(frame);
    f
}

/// Audio is a 440 Hz tone that is loud in odd seconds and quiet in even ones, so
/// the volume changes at the same moments as the picture.
fn gain_at(sample: usize) -> f32 {
    if (sample / RATE as usize) % 2 == 1 {
        0.5
    } else {
        0.05
    }
}

/// Writes `seconds` of video and the test tone. Returns the muxer unfinished.
fn write_clip(path: &Path, format: &str, mux_options: &[(&str, &str)], seconds: i64) -> Muxer {
    write_delayed_clip(path, format, mux_options, seconds, 0)
}

/// Like `write_clip`, with sound that starts after `delay` samples.
fn write_delayed_clip(
    path: &Path,
    format: &str,
    mux_options: &[(&str, &str)],
    seconds: i64,
    delay: i64,
) -> Muxer {
    let mut video = VideoEncoder::open(&video_params("libopenh264")).unwrap();
    let mut audio = AudioEncoder::open(&AudioEncoderParams {
        codec: "aac".into(),
        sample_rate: RATE,
        channels: 2,
        bit_rate: Some(160_000),
        options: vec![],
        global_header: true,
    })
    .unwrap();
    let mut muxer = Muxer::to_file(path, format).unwrap();
    let v = muxer
        .add_stream(&video.params().unwrap(), &MuxerStream::default())
        .unwrap();
    let a = muxer
        .add_stream(
            &audio.params().unwrap(),
            &MuxerStream {
                title: Some("Test tone".into()),
                is_default: true,
            },
        )
        .unwrap();
    let options: Vec<_> = mux_options
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    muxer.write_header(&[], &options).unwrap();

    let per_frame = (RATE / 30) as usize;
    let mut sample = 0usize;
    let mut packets = Vec::new();
    for n in 0..seconds * 30 {
        video.send(&picture(n)).unwrap();
        while let Some(p) = video.receive().unwrap() {
            muxer.write(p, v).unwrap();
        }
        let tone: Vec<f32> = (0..per_frame)
            .map(|i| gain_at(sample + i) * (TAU * 440.0 * (sample + i) as f32 / RATE as f32).sin())
            .collect();
        sample += per_frame;
        audio.push(&[&tone, &tone], &mut packets).unwrap();
        for mut p in packets.drain(..) {
            p.shift(delay);
            muxer.write(p, a).unwrap();
        }
    }
    video.finish().unwrap();
    while let Some(p) = video.receive().unwrap() {
        muxer.write(p, v).unwrap();
    }
    audio.finish(&mut packets).unwrap();
    for mut p in packets.drain(..) {
        p.shift(delay);
        muxer.write(p, a).unwrap();
    }
    muxer
}

struct Contents {
    frames: Vec<(i64, u8)>,
    left: Vec<f32>,
    /// Timestamp of the first audio sample.
    audio_start_ns: i64,
}

fn read_back(path: &Path) -> Contents {
    let options = MediaDecoderOptions {
        audio_rate: RATE,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(path, options, Interrupt::new()).unwrap();
    let mut out = Contents {
        frames: vec![],
        left: vec![],
        audio_start_ns: 0,
    };
    loop {
        match decoder.next().unwrap() {
            Decoded::Video { frame, pts_ns } => {
                assert_eq!(frame.format(), Some(PixelFormat::Nv12));
                let middle = frame.stride(0) * 180 + 320;
                out.frames.push((pts_ns, frame.plane(0).unwrap()[middle]));
            }
            Decoded::Audio { planes, pts_ns } => {
                if out.left.is_empty() {
                    out.audio_start_ns = pts_ns;
                }
                out.left.extend_from_slice(&planes[0]);
            }
            Decoded::End => return out,
        }
    }
}

/// Frequency from zero crossings, ignoring the encoder's start-up and tail.
fn frequency(samples: &[f32]) -> f32 {
    let body = &samples[4096..samples.len() - 4096];
    let crossings = body
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count();
    crossings as f32 * RATE as f32 / body.len() as f32
}

/// Times at which the tone switches from quiet to loud, in nanoseconds.
fn loud_starts(got: &Contents) -> Vec<i64> {
    let window = 240; // 5 ms
    let loud: Vec<bool> = got
        .left
        .chunks(window)
        .map(|c| c.iter().fold(0f32, |m, v| m.max(v.abs())) > 0.25)
        .collect();
    (1..loud.len())
        .filter(|i| loud[*i] && !loud[*i - 1])
        .map(|i| got.audio_start_ns + (i * window) as i64 * 1_000_000_000 / RATE as i64)
        .collect()
}

fn assert_contents(path: &Path, seconds: i64) {
    let got = read_back(path);
    assert_eq!(got.frames.len() as i64, seconds * 30, "frame count");
    for (n, (pts, luma)) in got.frames.iter().enumerate() {
        let expected = FPS.frame_time_ns(n as i64);
        assert!(
            (pts - expected).abs() < 2_000_000,
            "frame {n} is at {pts}, expected {expected}"
        );
        assert!(
            luma.abs_diff(luma_at(n as i64)) <= 6,
            "frame {n} has luma {luma}"
        );
    }
    let hz = frequency(&got.left);
    assert!((hz - 440.0).abs() < 2.0, "tone is {hz} Hz");
    let length = got.left.len() as f32 / RATE as f32;
    assert!(
        (length - seconds as f32).abs() < 0.1,
        "audio lasts {length} s"
    );

    // The picture changes and the tone becomes loud at the same moments.
    let audio = loud_starts(&got);
    let picture: Vec<i64> = (1..seconds)
        .step_by(2)
        .map(|s| got.frames[s as usize * 30].0)
        .collect();
    assert_eq!(audio.len(), picture.len(), "volume changes at {audio:?}");
    for (a, v) in audio.iter().zip(&picture) {
        assert!(
            (a - v).abs() < 12_000_000,
            "audio is {} ms off",
            (a - v) as f64 / 1e6
        );
    }
}

/// Names of the top-level boxes of an MP4 file.
fn mp4_boxes(path: &Path) -> Vec<String> {
    let data = std::fs::read(path).unwrap();
    let (mut at, mut names) = (0usize, Vec::new());
    while at + 8 <= data.len() {
        let short = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        names.push(String::from_utf8_lossy(&data[at + 4..at + 8]).into_owned());
        at += match short {
            0 => break,
            1 => u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap()) as usize,
            n => n,
        };
    }
    names
}

#[test]
fn mkv_round_trip_preserves_picture_tone_and_timing() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    // The name checks Unicode, spaces and characters FFmpeg treats specially.
    let path = dir.path().join("Запись 100% #1.mkv");
    write_clip(&path, "matroska", &[], 4).finish().unwrap();
    assert_contents(&path, 4);

    let info = probe(&path).unwrap();
    assert!(
        (3950..=4100).contains(&info.duration_ms),
        "duration {}",
        info.duration_ms
    );
    let v = info.video().unwrap();
    assert_eq!((v.codec.as_str(), v.width, v.height), ("h264", 640, 360));
    let a = info.audio_streams().next().unwrap();
    assert_eq!(
        (a.codec.as_str(), a.channels, a.title.as_str()),
        ("aac", 2, "Test tone")
    );
}

#[test]
fn remux_to_mp4_keeps_the_content() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let (mkv, mp4) = (dir.path().join("a.mkv"), dir.path().join("a.mp4"));
    write_clip(&mkv, "matroska", &[], 3).finish().unwrap();
    let mut seen = Vec::new();
    remux(&mkv, &mp4, "mp4", Interrupt::new(), |p| seen.extend(p)).unwrap();
    assert_contents(&mp4, 3);
    assert_eq!(seen.last(), Some(&1.0));
    assert!(
        seen.windows(2).all(|w| w[0] <= w[1]),
        "progress goes backwards: {seen:?}"
    );

    // An existing file is never overwritten.
    let err = remux(&mkv, &mp4, "mp4", Interrupt::new(), |_| {}).unwrap_err();
    assert_eq!(err.kind, ErrorKind::AlreadyExists);
    assert_contents(&mp4, 3);
}

#[test]
fn cancelled_remux_removes_only_its_own_output() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let (mkv, mp4) = (dir.path().join("a.mkv"), dir.path().join("a.mp4"));
    write_clip(&mkv, "matroska", &[], 2).finish().unwrap();
    let interrupt = Interrupt::new();
    let trigger = interrupt.clone();
    let err = remux(&mkv, &mp4, "mp4", interrupt, |_| trigger.cancel()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(mkv.exists() && !mp4.exists());
}

const MP4_OPTIONS: &[(&str, &str)] = &[
    ("movflags", "+hybrid_fragmented+frag_keyframe+delay_moov"),
    ("min_frag_duration", "500000"),
];

#[test]
fn finished_mp4_is_a_regular_file() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    write_clip(&path, "mp4", MP4_OPTIONS, 3).finish().unwrap();
    assert_contents(&path, 3);
    let boxes = mp4_boxes(&path);
    assert!(
        boxes.contains(&"moov".into()) && !boxes.contains(&"moof".into()),
        "{boxes:?}"
    );
}

#[test]
fn mp4_survives_a_crash_while_recording() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    // Dropping without `finish` leaves the file as a crash would: no trailer.
    drop(write_clip(&path, "mp4", MP4_OPTIONS, 5));
    assert!(
        mp4_boxes(&path).contains(&"moof".into()),
        "the file should still be fragmented"
    );
    let got = read_back(&path);
    assert!(
        got.frames.len() >= 90,
        "only {} of 150 frames were readable",
        got.frames.len()
    );
}

#[test]
fn mkv_survives_a_crash_while_recording() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mkv");
    drop(write_clip(
        &path,
        "matroska",
        &[("cluster_time_limit", "1000")],
        5,
    ));
    let got = read_back(&path);
    assert!(
        got.frames.len() >= 90,
        "only {} of 150 frames were readable",
        got.frames.len()
    );
}

#[test]
fn seeking_lands_on_the_requested_position() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mkv");
    write_clip(&path, "matroska", &[], 4).finish().unwrap();
    let options = MediaDecoderOptions {
        audio_rate: RATE,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(&path, options, Interrupt::new()).unwrap();
    decoder.seek(2_000_000_000).unwrap();
    let first = loop {
        if let Decoded::Video { pts_ns, .. } = decoder.next().unwrap() {
            break pts_ns;
        }
    };
    assert!(
        (first - 2_000_000_000).abs() < 40_000_000,
        "landed at {first}"
    );
}

/// The first 50 ms of sound, exactly from position zero.
fn first_samples(decoder: &mut MediaDecoder) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    while out.len() < 2400 {
        match decoder.next().unwrap() {
            Decoded::Audio { planes, pts_ns } => {
                let before = (-pts_ns).max(0) * RATE as i64 / 1_000_000_000;
                out.extend(planes[0].iter().skip(before as usize));
            }
            Decoded::Video { .. } => {}
            Decoded::End => panic!("the sound is too short"),
        }
    }
    out.truncate(2400);
    out
}

fn assert_rewinding_changes_nothing(path: &Path) {
    let options = MediaDecoderOptions {
        audio_rate: RATE,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(path, options, Interrupt::new()).unwrap();
    let first = first_samples(&mut decoder);
    assert!(
        first.iter().any(|v| v.abs() > 0.02),
        "{path:?} starts with silence"
    );
    for _ in 0..2 {
        decoder.seek(0).unwrap();
        let again = first_samples(&mut decoder);
        let off = first
            .iter()
            .zip(&again)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(
            off < 1e-3,
            "{path:?} differs by up to {off} after rewinding"
        );
    }
}

#[test]
fn sound_is_complete_after_rewinding() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    for format in ["mp4", "mov", "matroska", "mpegts"] {
        let path = dir.path().join(format);
        write_clip(&path, format, &[], 1).finish().unwrap();
        assert_rewinding_changes_nothing(&path);
    }
}

/// Everything is read again, also when the sound starts long after the pictures.
#[test]
fn nothing_is_skipped_after_rewinding() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    for format in ["mp4", "mov", "matroska", "mpegts"] {
        for delay in [0, 24_000] {
            let path = dir.path().join(format!("{format}{delay}"));
            write_delayed_clip(&path, format, &[], 1, delay)
                .finish()
                .unwrap();
            let options = MediaDecoderOptions {
                audio_rate: RATE,
                audio_channels: 2,
            };
            let mut decoder = MediaDecoder::open(&path, options, Interrupt::new()).unwrap();
            let mut read = || {
                let (mut pictures, mut samples) = (Vec::new(), 0);
                loop {
                    match decoder.next().unwrap() {
                        Decoded::Video { pts_ns, .. } => pictures.push(pts_ns),
                        Decoded::Audio { planes, .. } => samples += planes[0].len(),
                        Decoded::End => break,
                    }
                }
                decoder.seek(0).unwrap();
                (pictures, samples)
            };
            let first = read();
            assert_eq!(first.0.len(), 30);
            let again = read();
            assert_eq!(first.0, again.0, "{format}, sound after {delay} samples");
            // Matroska delivers the silent block before late sound only after rewinding.
            let extra = if delay > 0 { 1024 } else { 0 };
            assert!(
                (first.1..=first.1 + extra).contains(&again.1),
                "{format}: {}",
                again.1
            );
        }
    }
}

/// The header is longer than the time that is read ahead of other formats.
#[test]
fn uncompressed_sound_never_starts_inside_the_header() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    let tone = |i: u32| (8000.0 * (TAU * 440.0 * i as f32 / RATE as f32).sin()) as i16;
    let data: Vec<u8> = (0..RATE)
        .flat_map(|i| [tone(i), tone(i)])
        .flat_map(i16::to_le_bytes)
        .collect();
    let extra = [0x55u8; 60_000];
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((4 + 24 + 8 + extra.len() as u32 + 8 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend([1u16, 2].map(u16::to_le_bytes).concat());
    file.extend([RATE, RATE * 4].map(u32::to_le_bytes).concat());
    file.extend([4u16, 16].map(u16::to_le_bytes).concat());
    file.extend(b"JUNK");
    file.extend((extra.len() as u32).to_le_bytes());
    file.extend(extra);
    file.extend(b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    std::fs::write(&path, file).unwrap();
    assert_rewinding_changes_nothing(&path);
}

#[test]
fn failures_are_reported_clearly() {
    setup();
    // Folder does not exist.
    let mut muxer = Muxer::to_file(Path::new(r"Z:\no\such\folder\a.mkv"), "matroska").unwrap();
    let video = VideoEncoder::open(&video_params("libopenh264")).unwrap();
    muxer
        .add_stream(&video.params().unwrap(), &MuxerStream::default())
        .unwrap();
    assert!(muxer.write_header(&[], &[]).is_err());

    let err = VideoEncoder::open(&video_params("not_an_encoder"))
        .err()
        .unwrap();
    assert_eq!(err.kind, ErrorKind::Unsupported);

    // Misspelled options must not be ignored silently.
    let mut params = video_params("libopenh264");
    params.options.push(("no_such_option".into(), "1".into()));
    let err = VideoEncoder::open(&params).err().unwrap();
    assert!(err.message.contains("no_such_option"), "{}", err.message);

    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.mkv");
    std::fs::write(&text, "this is not a video").unwrap();
    assert!(probe(&text).is_err());
    assert_eq!(
        probe(&dir.path().join("missing.mkv")).unwrap_err().kind,
        ErrorKind::NotFound
    );
}

#[test]
fn playlists_cannot_open_network_urls() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("list.m3u8");
    std::fs::write(
        &list,
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nhttp://127.0.0.1:9/a.ts\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    assert!(probe(&list).is_err());
}

#[test]
fn containers_know_their_codecs() {
    setup();
    assert!(container_supports("matroska", "flac"));
    assert!(container_supports("mp4", "aac"));
    assert!(!container_supports("webm", "libopenh264"));
}
