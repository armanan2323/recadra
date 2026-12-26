//! Level meters.

use recadra_core::SourceId;
use serde::Serialize;
use ts_rs::TS;

use crate::BLOCK_NS;
use crate::dsp::gain_to_db;

/// Level of one channel in decibels relative to full scale, -100 for silence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Level {
    /// Loudest sample since the previous report.
    pub peak: f32,
    /// Average level over about 300 ms.
    pub rms: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SourceLevel {
    pub source: SourceId,
    pub channels: Vec<Level>,
    /// The signal was too loud since the previous report and is distorted.
    pub clipped: bool,
}

/// Meters of all sources and tracks at one moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LevelReport {
    pub sources: Vec<SourceLevel>,
    /// One entry per track.
    pub tracks: Vec<Vec<Level>>,
    /// Tracks that were too loud, bit n for track n + 1.
    pub clipped_tracks: u8,
}

/// Time constant of the average.
const RMS_NS: f64 = 300_000_000.0;

#[derive(Debug, Default)]
pub(crate) struct Meter {
    peak: Vec<f32>,
    square: Vec<f32>,
    clipped: bool,
}

impl Meter {
    /// Adds a block after multiplying it with `gain`.
    pub fn add(&mut self, audio: &[Vec<f32>], gain: f32) {
        self.peak.resize(audio.len(), 0.0);
        self.square.resize(audio.len(), 0.0);
        let speed = 1.0 - (-(BLOCK_NS as f64) / RMS_NS).exp() as f32;
        for (channel, plane) in audio.iter().enumerate() {
            let (mut peak, mut sum) = (0f32, 0f32);
            for v in plane {
                peak = peak.max(v.abs());
                sum += v * v;
            }
            let peak = peak * gain;
            let square = sum / plane.len().max(1) as f32 * gain * gain;
            self.peak[channel] = self.peak[channel].max(peak);
            self.square[channel] += (square - self.square[channel]) * speed;
            self.clipped |= peak > 1.0;
        }
    }

    /// Returns the levels since the previous call and whether the signal clipped.
    pub fn take(&mut self) -> (Vec<Level>, bool) {
        let levels = self
            .peak
            .iter_mut()
            .zip(&self.square)
            .map(|(peak, square)| Level {
                peak: gain_to_db(std::mem::take(peak)),
                rms: gain_to_db(square.sqrt()),
            })
            .collect();
        (levels, std::mem::take(&mut self.clipped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BLOCK;
    use crate::resample::tests::sine;

    #[test]
    fn a_sine_wave_has_the_known_levels() {
        let mut meter = Meter::default();
        for chunk in sine(1000.0, 48_000.0, 48_000 * 3).chunks(BLOCK) {
            meter.add(&[chunk.to_vec(), vec![0.0; BLOCK]], 1.0);
        }
        let (levels, clipped) = meter.take();
        // Peak 0.5 is -6 dB, its average is 3 dB lower.
        assert!((levels[0].peak + 6.02).abs() < 0.05, "{levels:?}");
        assert!((levels[0].rms + 9.03).abs() < 0.05, "{levels:?}");
        assert_eq!(
            levels[1],
            Level {
                peak: -100.0,
                rms: -100.0
            }
        );
        assert!(!clipped);
        // The peak starts again after each report, the average continues.
        let (levels, _) = meter.take();
        assert_eq!(levels[0].peak, -100.0);
        assert!(levels[0].rms > -10.0);
    }

    #[test]
    fn clipping_is_noticed_once() {
        let mut meter = Meter::default();
        meter.add(&[vec![0.8; BLOCK]], 2.0);
        assert!(meter.take().1);
        meter.add(&[vec![0.8; BLOCK]], 1.0);
        assert!(!meter.take().1);
    }
}
