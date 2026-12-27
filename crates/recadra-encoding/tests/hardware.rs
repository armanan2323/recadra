//! Tests every encoder of this computer with real settings.
//!
//! Run with `cargo test -p recadra-encoding -- --ignored`.

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use common::*;
use recadra_core::{FrameRate, Size, Timestamp};
use recadra_encoding::catalog::EncoderFamily;
use recadra_encoding::detect::probe_encoder;
use recadra_encoding::*;
use recadra_ffmpeg::*;
use recadra_project::profile::{
    Container, EncoderPreset, RateControl, VideoCodec, VideoEncoderSettings,
};

const SIZE: Size = Size::new(1280, 720);
const FPS: FrameRate = FrameRate::whole(30);
const FRAMES: u64 = 70;

static PICTURES: LazyLock<Mutex<Vec<VideoFrame>>> = LazyLock::new(|| Mutex::new(pictures()));

/// A moving pattern with some noise, similar to a grainy camera picture.
fn pictures() -> Vec<VideoFrame> {
    let mut seed = 0x1234_5678u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    (0..FRAMES as usize)
        .map(|n| {
            let mut frame = VideoFrame::new(PixelFormat::Nv12, SIZE).unwrap();
            let stride = frame.stride(0);
            for (y, row) in frame.plane_mut(0).unwrap().chunks_mut(stride).enumerate() {
                for (x, v) in row.iter_mut().enumerate() {
                    let pattern = ((x + n * 6) / 24 + (y + n * 2) / 24) % 5;
                    *v = 60 + pattern as u8 * 25 + (random() % 14) as u8;
                }
            }
            frame.plane_mut(1).unwrap().fill(128);
            frame.set_color(ColorInfo::default());
            frame
        })
        .collect()
}

struct Clip {
    kbps: f64,
    frame_ms: f64,
    /// Distance between keyframes in milliseconds.
    keyframes: Vec<i64>,
}

/// Before a recording, the program prepares Quick Sync. Its test of the encoder works without.
fn prepare(info: &EncoderInfo) {
    quick_sync::prepare(|| info.family == EncoderFamily::Qsv).unwrap();
}

fn encode(info: &EncoderInfo, settings: &VideoEncoderSettings, purpose: Purpose) -> Clip {
    encode_into(Container::Mkv, info, settings, purpose)
}

/// Encodes all pictures and checks that a player finds each of them.
fn encode_into(
    container: Container,
    info: &EncoderInfo,
    settings: &VideoEncoderSettings,
    purpose: Purpose,
) -> Clip {
    let (_dir, path) = temp(&format!("clip.{}", container.extension()));
    let format = OutputFormat {
        size: SIZE,
        fps: FPS,
        color: ColorInfo::default(),
    };
    let candidates = [false, true]
        .map(|safe| video_params(info, settings, format, purpose, safe))
        .to_vec();
    prepare(info);
    let session = open(
        VideoConfig { candidates },
        None,
        file_sink(&path, container),
    )
    .unwrap_or_else(|e| panic!("{} {container:?} {settings:?}: {}", info.id, e.log_line()));
    let pictures: Vec<_> = PICTURES
        .lock()
        .unwrap()
        .iter()
        .map(|p| p.share().unwrap())
        .collect();
    session.begin(Timestamp(0), FPS, 0);
    let start = Instant::now();
    for tick in 0..FRAMES {
        while session.outcome().is_none() && session.status(tick).queue > 20 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(session.push(pictures[tick as usize].share().unwrap(), tick));
    }
    session.stop(FRAMES);
    finish(&session);
    let frame_ms = start.elapsed().as_secs_f64() * 1000.0 / FRAMES as f64;

    let mut keyframes = Vec::new();
    let mut frames = 0;
    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(&path, options, Interrupt::new()).unwrap();
    let mut last = -1;
    loop {
        match decoder.next().unwrap() {
            Decoded::Video { pts_ns, .. } => {
                assert!(pts_ns > last, "{}: frames out of order", info.id);
                last = pts_ns;
                frames += 1;
            }
            Decoded::Audio { .. } => {}
            Decoded::End => break,
        }
    }
    assert_eq!(frames, FRAMES, "{} {settings:?}", info.id);
    let mut reader = PacketReader::open(&path).unwrap();
    while let Some(packet) = reader.next_packet().unwrap() {
        if packet.is_key() {
            keyframes.extend(packet.pts_ns().map(|t| (t + 500_000) / 1_000_000));
        }
    }
    let bytes = std::fs::metadata(&path).unwrap().len();
    let kbps = bytes as f64 * 8.0 / 1000.0 / (FRAMES as f64 / FPS.as_f64());
    Clip {
        kbps,
        frame_ms,
        keyframes: keyframes.windows(2).map(|w| w[1] - w[0]).collect(),
    }
}

fn check(info: &EncoderInfo) -> String {
    let dir = tempfile::tempdir().unwrap();
    let state = probe_encoder(info, dir.path());
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "temporary files remain"
    );
    let EncoderState::Available { fps } = state else {
        return format!("{:12} {state:?}", info.id);
    };
    let mut report = format!("{:12} works, {fps} FPS in the test", info.id);
    let settings = |rate_control, preset| VideoEncoderSettings {
        codec: info.codec,
        rate_control,
        preset,
        keyframe_interval_s: 1,
        ..Default::default()
    };
    let presets: &[_] = if info.has_presets() {
        &[
            EncoderPreset::Performance,
            EncoderPreset::Balanced,
            EncoderPreset::Quality,
        ]
    } else {
        &[EncoderPreset::Balanced]
    };
    // Rate control of the encoder in Windows needs some time to settle.
    let limit = if info.family == EncoderFamily::MediaFoundation {
        14_000.0
    } else {
        11_000.0
    };
    for &preset in presets {
        let cbr = settings(RateControl::Cbr { kbps: 8000 }, preset);
        let clip = encode(info, &cbr, Purpose::Streaming);
        report += &format!("\n  {preset:?}: CBR 8000 -> {:.0} kbps", clip.kbps);
        assert!(
            (5000.0..limit).contains(&clip.kbps),
            "{} CBR: {} kbps",
            info.id,
            clip.kbps
        );
        // Some encoders add keyframes when the picture changes completely.
        let regular = clip.keyframes.iter().all(|ms| (1..=1000).contains(ms));
        assert!(
            regular && clip.keyframes.len() >= 2,
            "{}: {:?}",
            info.id,
            clip.keyframes
        );

        let vbr = settings(
            RateControl::Vbr {
                kbps: 8000,
                max_kbps: 12000,
            },
            preset,
        );
        let clip = encode(info, &vbr, Purpose::Recording);
        report += &format!(", VBR 8000-12000 -> {:.0} kbps", clip.kbps);
        assert!(
            (4000.0..16000.0).contains(&clip.kbps),
            "{} VBR: {} kbps",
            info.id,
            clip.kbps
        );

        let [good, small] = [18, 34].map(|level| {
            encode(
                info,
                &settings(RateControl::Quality { level }, preset),
                Purpose::Recording,
            )
        });
        report += &format!(
            ", quality 18 -> {:.0}, 34 -> {:.0} kbps, {:.1} ms per frame",
            good.kbps, small.kbps, good.frame_ms
        );
        assert!(
            good.kbps > small.kbps * 1.5,
            "{}: the level has no effect",
            info.id
        );
    }
    report
}

fn check_family(families: &[EncoderFamily]) {
    setup();
    for info in ENCODERS.iter().filter(|e| families.contains(&e.family)) {
        println!("{}", check(info));
    }
}

#[test]
#[ignore = "hardware: NVIDIA graphics card"]
fn nvenc_encodes_when_reported_as_available() {
    check_family(&[EncoderFamily::Nvenc]);
}

#[test]
#[ignore = "hardware: Intel or AMD graphics"]
fn qsv_and_amf_encode_when_reported_as_available() {
    check_family(&[EncoderFamily::Qsv, EncoderFamily::Amf]);
}

#[test]
#[ignore = "hardware: slow without a fast processor"]
fn openh264_and_x264_encode_when_reported_as_available() {
    check_family(&[
        EncoderFamily::OpenH264,
        EncoderFamily::X264,
        EncoderFamily::X265,
    ]);
}

#[test]
#[ignore = "hardware: slow without a fast processor"]
fn windows_encoder_encodes_when_reported_as_available() {
    check_family(&[EncoderFamily::MediaFoundation]);
}

#[test]
#[ignore = "hardware: slow without a fast processor"]
fn svt_av1_encodes_when_reported_as_available() {
    check_family(&[EncoderFamily::SvtAv1]);
}

#[test]
#[ignore = "hardware: needs an encoder for H.265"]
fn every_video_format_fits_into_mp4_and_mov() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        let works = |e: &&EncoderInfo| {
            e.codec == codec
                && matches!(probe_encoder(e, dir.path()), EncoderState::Available { .. })
        };
        let info = ENCODERS.iter().find(works);
        let info = info.unwrap_or_else(|| panic!("no encoder for {codec:?}"));
        let settings = VideoEncoderSettings {
            codec,
            preset: EncoderPreset::Performance,
            keyframe_interval_s: 1,
            ..Default::default()
        };
        for container in [Container::Mp4, Container::Mov] {
            if !container.video_codecs().contains(&codec) {
                continue;
            }
            let clip = encode_into(container, info, &settings, Purpose::Recording);
            println!("{} in {container:?}: {:.0} kbps", info.id, clip.kbps);
        }
    }
}

#[test]
#[ignore = "hardware: needs an encoder for H.264"]
fn detection_finds_a_working_encoder_and_remembers_it() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("encoders.json");
    let start = Instant::now();
    let first = detect(Some(&cache), "a", |e| probe_encoder(e, dir.path()));
    println!("all tests took {:.1} s", start.elapsed().as_secs_f32());
    assert!(
        !detect::choose(&first, VideoCodec::H264, None)
            .unwrap()
            .is_empty()
    );
    let again = detect(Some(&cache), "a", |_| panic!("must come from the file"));
    assert_eq!(first, again);
}

/// Keeps the times of all pictures.
#[derive(Clone, Default)]
struct Times {
    packets: Arc<Mutex<Vec<(i64, i64, bool)>>>,
    keyframe: Arc<Mutex<Arc<AtomicBool>>>,
}

impl PacketSink for Times {
    fn start(
        &mut self,
        _: Vec<recadra_encoding::StreamInfo>,
        keyframe: Arc<AtomicBool>,
    ) -> recadra_core::Result<()> {
        *self.keyframe.lock().unwrap() = keyframe;
        Ok(())
    }

    fn write(&mut self, packet: Packet, _: usize) -> recadra_core::Result<()> {
        let times = (
            packet.dts().unwrap(),
            packet.pts().unwrap(),
            packet.is_key(),
        );
        self.packets.lock().unwrap().push(times);
        Ok(())
    }

    fn finish(&mut self) -> recadra_core::Result<()> {
        Ok(())
    }
}

/// Pushes `ticks` and returns decoding time, display time and type of every packet.
fn times(
    info: &EncoderInfo,
    preset: EncoderPreset,
    ticks: impl Iterator<Item = u64>,
    keyframes: &[u64],
) -> Vec<(i64, i64, bool)> {
    let fps = FrameRate::whole(120);
    let settings = VideoEncoderSettings {
        codec: info.codec,
        rate_control: RateControl::Cbr { kbps: 6000 },
        preset,
        keyframe_interval_s: 2,
        ..Default::default()
    };
    let format = OutputFormat {
        size: common::SIZE,
        fps,
        color: ColorInfo::default(),
    };
    let candidates = [false, true]
        .map(|safe| video_params(info, &settings, format, Purpose::Streaming, safe))
        .to_vec();
    let sink = Times::default();
    prepare(info);
    let session = open(VideoConfig { candidates }, None, sink.clone()).unwrap();
    session.begin(Timestamp(0), fps, 0);
    let pictures = [picture(60, common::SIZE), picture(110, common::SIZE)];
    let mut end = 0;
    for tick in ticks {
        // While so many pictures wait, no copies are made for those that are missing.
        while session.outcome().is_none() && session.status(tick).queue > 28 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if keyframes.contains(&tick) {
            sink.keyframe.lock().unwrap().store(true, Ordering::Release);
        }
        let picture = &pictures[(tick / 40 % 2) as usize];
        assert!(session.push(picture.share().unwrap(), tick));
        end = tick + 1;
    }
    session.stop(end);
    finish(&session);
    sink.packets.lock().unwrap().clone()
}

/// Every container and every server needs increasing decoding times that are not later than
/// the display times, also when pictures were left out or keyframes were requested.
fn check_times(families: &[EncoderFamily]) {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    // A computer that is a little too slow, and one that stopped for a moment.
    let slow = || (0..260).filter(|t| t % 17 != 5 && t % 17 != 6);
    let cases: [(&str, Vec<u64>, &[u64]); 5] = [
        ("without gaps", (0..260).collect(), &[]),
        ("too slow", slow().collect(), &[]),
        ("stopped", (0..100).chain(131..260).collect(), &[]),
        ("keyframes", (0..260).collect(), &[50, 131, 132, 200]),
        (
            "all together",
            slow().filter(|t| !(100..131).contains(t)).collect(),
            &[50, 131, 200],
        ),
    ];
    for info in ENCODERS.iter().filter(|e| families.contains(&e.family)) {
        if !matches!(
            probe_encoder(info, dir.path()),
            EncoderState::Available { .. }
        ) {
            continue;
        }
        let presets: &[_] = if info.has_presets() {
            &[EncoderPreset::Balanced, EncoderPreset::Quality]
        } else {
            &[EncoderPreset::Balanced]
        };
        for &preset in presets {
            for (name, ticks, keyframes) in &cases {
                let packets = times(info, preset, ticks.iter().copied(), keyframes);
                let label = format!("{} {preset:?}, {name}", info.id);
                let shown: BTreeSet<_> = packets.iter().map(|p| p.1 as u64).collect();
                let pushed: BTreeSet<_> = ticks.iter().copied().collect();
                if shown.len() != packets.len()
                    || shown.last() != pushed.last()
                    || !shown.is_superset(&pushed)
                {
                    problems.push(format!("{label}: pictures are missing or have other times"));
                }
                let all = pushed.last().map_or(0, |last| *last as usize + 1);
                if pushed.len() < all && shown.len() == all {
                    problems.push(format!("{label}: the encoder never saw a gap"));
                }
                for w in packets.windows(2).filter(|w| w[1].0 <= w[0].0) {
                    problems.push(format!("{label}: {:?} follows {:?}", w[1], w[0]));
                }
                for p in packets.iter().filter(|p| p.0 > p.1) {
                    problems.push(format!("{label}: decoded after it is shown {p:?}"));
                }
            }
        }
        println!("{} checked", info.id);
    }
    let some = problems[..problems.len().min(40)].join("\n");
    assert!(problems.is_empty(), "{} problems\n{some}", problems.len());
}

#[test]
#[ignore = "hardware: NVIDIA graphics card"]
fn times_of_nvenc_stay_in_order_with_gaps_and_keyframes() {
    check_times(&[EncoderFamily::Nvenc]);
}

#[test]
#[ignore = "hardware: Intel or AMD graphics"]
fn times_of_qsv_and_amf_stay_in_order_with_gaps_and_keyframes() {
    check_times(&[EncoderFamily::Qsv, EncoderFamily::Amf]);
}

#[test]
#[ignore = "hardware: slow without a fast processor"]
fn times_of_software_stay_in_order_with_gaps_and_keyframes() {
    check_times(&[
        EncoderFamily::OpenH264,
        EncoderFamily::MediaFoundation,
        EncoderFamily::SvtAv1,
        EncoderFamily::X264,
        EncoderFamily::X265,
    ]);
}
