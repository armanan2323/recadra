//! What the user hears. Sound is analysed in memory and never stored.

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use recadra_app::signal::{Signal, play};
use recadra_audio::DeviceCapture;
use recadra_audio::timeline::Reader;
use recadra_core::{InputStatus, now};
use recadra_devices::AudioFlow;

/// Strength of a tone in some sound with 48000 samples per second.
fn tone(sound: &[f32], frequency: f64) -> f64 {
    let (mut s, mut c) = (0.0, 0.0);
    for (i, v) in sound.iter().enumerate() {
        let (sin, cos) = (TAU * frequency * i as f64 / 48_000.0).sin_cos();
        s += f64::from(*v) * sin;
        c += f64::from(*v) * cos;
    }
    s.hypot(c) * 2.0 / sound.len() as f64
}

#[test]
#[ignore = "hardware: needs speakers or headphones"]
fn a_signal_reaches_the_speakers() {
    let capture = DeviceCapture::open(AudioFlow::Output, None, 2);
    let end = Instant::now() + Duration::from_secs(5);
    while capture.status() != InputStatus::Live {
        assert!(Instant::now() < end, "{:?}", capture.status());
        std::thread::sleep(Duration::from_millis(10));
    }
    let start = now();
    play(Signal::Saved);
    let called = (now() - start) / 1_000_000;
    std::thread::sleep(Duration::from_millis(1100));

    let mut sound = vec![vec![0.0; 48_000]; 2];
    Reader::default().read(capture.timeline(), start, &mut sound);
    // Its three notes follow each other. The windows are 40 ms long.
    let notes = [1046.5, 1318.5, 1568.0].map(|frequency| {
        let strength = sound[0].windows(1920).step_by(480);
        let (at, top) = strength
            .map(|part| tone(part, frequency))
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        println!("{frequency} Hz: {top:.3} after {} ms", at * 10);
        (at, top)
    });
    println!("playing took {called} ms of the caller");
    assert!(notes.iter().all(|(_, top)| *top > 0.05), "{notes:?}");
    assert!(notes.is_sorted_by_key(|(at, _)| *at), "{notes:?}");
}
