//! Short sounds that tell what a key has done while a game covers everything else.

use std::f32::consts::TAU;
use std::sync::LazyLock;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Something runs from now on.
    On,
    Off,
    Saved,
    Failed,
}

const RATE: u32 = 44_100;
const VOLUME: f32 = 0.3;

/// Notes that follow each other: frequency and seconds. The direction tells what happened.
const fn notes(signal: Signal) -> &'static [(f32, f32)] {
    match signal {
        Signal::On => &[(587.3, 0.09), (880.0, 0.15)],
        Signal::Off => &[(880.0, 0.09), (587.3, 0.15)],
        Signal::Saved => &[(1046.5, 0.07), (1318.5, 0.07), (1568.0, 0.18)],
        Signal::Failed => &[(311.1, 0.13), (0.0, 0.05), (311.1, 0.22)],
    }
}

fn samples(signal: Signal) -> Vec<i16> {
    let note = |&(frequency, seconds): &(f32, f32)| {
        let len = (seconds * RATE as f32) as usize;
        (0..len).map(move |n| {
            let time = n as f32 / RATE as f32;
            // Soft edges, because sudden ones click.
            let rise = (time / 0.004).min(1.0);
            let fall = ((seconds - time) / 0.05).clamp(0.0, 1.0);
            // The second harmonic makes low notes audible on small speakers.
            let wave = (TAU * frequency * time).sin() + 0.3 * (TAU * 2.0 * frequency * time).sin();
            (wave / 1.3 * VOLUME * rise * fall * f32::from(i16::MAX)) as i16
        })
    };
    notes(signal).iter().flat_map(note).collect()
}

/// A complete WAV file with one channel.
fn wave_file(samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + data as usize);
    file.extend(b"RIFF");
    file.extend((36 + data).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    // Uncompressed, one channel.
    file.extend(1u16.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(data.to_le_bytes());
    file.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    file
}

/// Plays a signal on the default device without waiting for its end.
pub fn play(signal: Signal) {
    static FILES: LazyLock<[Vec<u8>; 4]> = LazyLock::new(|| {
        [Signal::On, Signal::Off, Signal::Saved, Signal::Failed].map(|s| wave_file(&samples(s)))
    });
    let file = &FILES[signal as usize];
    let how = SND_MEMORY | SND_ASYNC | SND_NODEFAULT;
    // SAFETY: with `SND_MEMORY`, the pointer refers to a complete WAV file. It is never freed,
    // because Windows reads it after the call as well.
    if !unsafe { PlaySoundW(PCWSTR(file.as_ptr().cast()), None, how) }.as_bool() {
        tracing::debug!(?signal, "the signal cannot be played");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Signal; 4] = [Signal::On, Signal::Off, Signal::Saved, Signal::Failed];

    #[test]
    fn signals_are_short_different_and_do_not_click() {
        for (n, signal) in ALL.into_iter().enumerate() {
            assert_eq!(signal as usize, n);
            let sound = samples(signal);
            assert!(sound.len() < RATE as usize / 2, "{signal:?} is too long");
            let peak = sound.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((5_000..12_000).contains(&peak), "{signal:?}: {peak}");
            let (first, last) = (sound[0], sound[sound.len() - 1]);
            assert!(first.abs() < 50 && last.abs() < 50, "{first} {last}");
            for other in &ALL[..n] {
                assert_ne!(notes(signal), notes(*other));
            }
        }
    }

    #[test]
    fn a_wave_file_is_complete() {
        let file = wave_file(&[1, -2, 3]);
        assert_eq!(file.len(), 50);
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!((number(4), number(16), number(40)), (42, 16, 6));
        assert_eq!((number(24), number(28)), (44_100, 88_200));
        assert_eq!(&file[44..], [1, 0, 254, 255, 3, 0]);
    }
}
