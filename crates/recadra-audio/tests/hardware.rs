//! Tests with real audio devices. Sound is analysed in memory and never stored.

use std::time::{Duration, Instant};

use recadra_audio::monitor::MonitorOutput;
use recadra_audio::timeline::Reader;
use recadra_audio::{BLOCK, BLOCK_NS, DeviceCapture};
use recadra_core::{InputStatus, Timestamp, now};
use recadra_devices::AudioFlow;

fn wait_live(what: &str, status: impl Fn() -> InputStatus) {
    let end = Instant::now() + Duration::from_secs(5);
    while status() != InputStatus::Live {
        assert!(Instant::now() < end, "{what}: {:?}", status());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Strength of a 1 kHz tone in each block.
fn tone(block: &[f32]) -> f64 {
    let (mut s, mut c) = (0.0, 0.0);
    for (i, v) in block.iter().enumerate() {
        let (sin, cos) = (std::f64::consts::TAU * i as f64 / 48.0).sin_cos();
        s += *v as f64 * sin;
        c += *v as f64 * cos;
    }
    (s * s + c * c).sqrt() * 2.0 / block.len() as f64
}

/// Plays short, very quiet tones and captures what the speakers get. The time between
/// both shows whether timestamps of playback and capture agree, which is the base for
/// keeping sound and picture together.
#[test]
#[ignore = "hardware: needs speakers or headphones"]
fn played_sound_is_captured_at_the_right_time() {
    let latency = 60_000_000;
    let monitor = MonitorOutput::open(None, 2);
    monitor.set_mixer_latency(latency);
    let capture = DeviceCapture::open(AudioFlow::Output, None, 2);
    wait_live("playback", || monitor.status());
    wait_live("capture", || capture.status());
    println!("{:?}", capture.device().unwrap());

    let start = now().as_ns() / BLOCK_NS * BLOCK_NS;
    let bursts = [40i64, 70, 100];
    for block in 0..140 {
        let time = Timestamp(start + block * BLOCK_NS);
        let left = time.offset_ns(latency) - now();
        std::thread::sleep(Duration::from_nanos(left.max(0) as u64));
        let on = bursts.iter().any(|b| (*b..*b + 3).contains(&block));
        monitor.timeline().push(Some(time), BLOCK, |_, i| {
            let angle = std::f64::consts::TAU * i as f64 / 48.0;
            if on { angle.sin() as f32 * 0.0056 } else { 0.0 }
        });
    }
    std::thread::sleep(Duration::from_millis(150));

    // Looks for each burst around its expected time in steps of one millisecond.
    let delay = latency + 40_000_000;
    let mut reader = Reader::default();
    let mut errors = Vec::new();
    for burst in bursts {
        let from = Timestamp(start + burst * BLOCK_NS + delay - 60_000_000);
        let mut audio = vec![vec![0.0; 48 * 160]; 2];
        reader.reset();
        reader.read(capture.timeline(), from, &mut audio);
        let strength: Vec<f64> = audio[0].windows(48 * 5).step_by(48).map(tone).collect();
        let top = strength.iter().cloned().fold(0.0, f64::max);
        assert!(
            top > 0.002,
            "the tone was not captured, strongest signal {top:.5}"
        );
        // The window is 5 ms long, so half the strength is reached in its middle.
        let begin = strength.iter().position(|s| *s > top / 2.0).unwrap() as i64 + 2;
        errors.push(begin - 60);
    }
    println!("offsets in ms: {errors:?}");
    let spread = errors.iter().max().unwrap() - errors.iter().min().unwrap();
    assert!(spread <= 2, "timing is unstable: {errors:?}");
    // Buffers of the driver are part of it, for example 26 ms with one from Realtek. Sound that
    // is early gets noticed from about 45 ms on.
    assert!(
        errors.iter().all(|e| e.abs() <= 35),
        "timing is off: {errors:?}"
    );
}

#[test]
#[ignore = "hardware: needs a microphone"]
fn a_microphone_delivers_without_gaps() {
    let capture = DeviceCapture::open(AudioFlow::Input, None, 2);
    wait_live("microphone", || capture.status());
    println!("{:?}", capture.device().unwrap());
    std::thread::sleep(Duration::from_millis(300));
    let first = capture.timeline().end().unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let end = capture.timeline().end().unwrap();
    let advanced = (end - first) / 1_000_000;
    let behind = (now() - end) / 1_000_000;
    println!("advanced {advanced} ms, {behind} ms behind");
    assert!((900..1100).contains(&advanced));
    assert!(
        (0..60).contains(&behind),
        "the mixer waits 60 ms, the device needs {behind}"
    );
}

#[test]
#[ignore = "hardware: needs audio devices"]
fn a_missing_device_is_reported() {
    let capture = DeviceCapture::open(AudioFlow::Input, Some("missing".into()), 2);
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let InputStatus::Failed { reason } = capture.status() {
            assert!(reason.contains("not connected"), "{reason}");
            break;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "hardware: needs audio devices"]
fn devices_can_be_opened_and_closed_repeatedly() {
    for _ in 0..8 {
        let capture = DeviceCapture::open(AudioFlow::Output, None, 2);
        wait_live("capture", || capture.status());
        let monitor = MonitorOutput::open(None, 6);
        wait_live("playback with six channels", || monitor.status());
    }
}
