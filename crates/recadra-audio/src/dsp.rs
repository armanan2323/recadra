//! Audio filters.

use nnnoiseless::DenoiseState;
use recadra_core::{FilterId, Result};
use recadra_scenes::filter::*;
use recadra_scenes::{Filter, FilterKind};

use crate::{BLOCK, Planes, SAMPLE_RATE, silence};

/// Changes sound in place. All channels have the same length.
pub trait Processor: Send {
    fn process(&mut self, audio: &mut [Vec<f32>]);

    /// Applies changed settings without interrupting the sound. Returns false when the
    /// processor cannot handle them and must be created again.
    fn configure(&mut self, kind: &FilterKind) -> bool;

    /// Delay in samples that the processor adds.
    fn latency(&self) -> usize {
        0
    }
}

/// Creates processors for plugin filters. Arguments are the settings and the number of
/// channels.
pub type PluginFactory = dyn Fn(&PluginFilter, usize) -> Result<Box<dyn Processor>> + Send + Sync;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Decibels relative to full scale, at least -100.
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-5).log10()
}

/// Factor by which a one-pole filter moves each sample to settle within `ms`.
fn step(ms: f32) -> f32 {
    1.0 - (-1000.0 / (ms.max(0.01) * SAMPLE_RATE as f32)).exp()
}

/// Loudest channel of a frame.
fn peak(audio: &[Vec<f32>], frame: usize) -> f32 {
    audio
        .iter()
        .fold(0.0, |max, plane| max.max(plane[frame].abs()))
}

fn frames(audio: &[Vec<f32>]) -> usize {
    audio.first().map_or(0, Vec::len)
}

struct GainStage {
    target: f32,
    current: f32,
}

impl Processor for GainStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        let step = step(5.0);
        let start = self.current;
        for plane in audio {
            self.current = start;
            for v in plane {
                self.current += (self.target - self.current) * step;
                *v *= self.current;
            }
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let FilterKind::Gain(f) = kind else {
            return false;
        };
        self.target = db_to_gain(f.db);
        true
    }
}

/// Second-order Butterworth high-pass.
struct HighPassStage {
    b: [f64; 3],
    a: [f64; 2],
    state: Vec<[f64; 2]>,
}

impl HighPassStage {
    fn tune(&mut self, frequency: f32) {
        let w = std::f64::consts::TAU * frequency as f64 / SAMPLE_RATE as f64;
        let (sin, cos) = w.sin_cos();
        let alpha = sin * std::f64::consts::FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        self.b = [
            (1.0 + cos) / 2.0 / a0,
            -(1.0 + cos) / a0,
            (1.0 + cos) / 2.0 / a0,
        ];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }
}

impl Processor for HighPassStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        for (plane, s) in audio.iter_mut().zip(&mut self.state) {
            for v in plane {
                let x = *v as f64;
                let y = self.b[0] * x + s[0];
                s[0] = self.b[1] * x - self.a[0] * y + s[1];
                s[1] = self.b[2] * x - self.a[1] * y;
                *v = y as f32;
            }
            // Avoids slow calculations with extremely small numbers after silence.
            s.iter_mut()
                .filter(|v| v.abs() < 1e-20)
                .for_each(|v| *v = 0.0);
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let FilterKind::HighPass(f) = kind else {
            return false;
        };
        self.tune(f.frequency_hz);
        true
    }
}

struct GateStage {
    settings: NoiseGate,
    level: f32,
    open: bool,
    held: f32,
    gain: f32,
}

impl Processor for GateStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        let ms = 1000.0 / SAMPLE_RATE as f32;
        let s = &self.settings;
        let (open, close) = (db_to_gain(s.open_db), db_to_gain(s.close_db));
        let (attack, release) = (ms / s.attack_ms.max(ms), ms / s.release_ms.max(ms));
        let decay = 1.0 - step(10.0);
        for i in 0..frames(audio) {
            self.level = peak(audio, i).max(self.level * decay);
            if self.level > open {
                self.open = true;
            }
            if self.level >= close {
                self.held = 0.0;
            } else {
                self.held += ms;
                if self.held > s.hold_ms {
                    self.open = false;
                }
            }
            let change = if self.open { attack } else { -release };
            self.gain = (self.gain + change).clamp(0.0, 1.0);
            audio.iter_mut().for_each(|plane| plane[i] *= self.gain);
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let FilterKind::NoiseGate(f) = kind else {
            return false;
        };
        self.settings = f.clone();
        true
    }
}

/// Compressor, expander and limiter: a level detector followed by a gain curve.
struct DynamicsStage {
    curve: Curve,
    attack: f32,
    release: f32,
    makeup: f32,
    envelope: f32,
}

#[derive(Clone, Copy)]
enum Curve {
    Compress { threshold: f32, ratio: f32 },
    Expand { threshold: f32, ratio: f32 },
    Limit { threshold: f32 },
}

impl DynamicsStage {
    fn new(kind: &FilterKind) -> Option<Self> {
        let (curve, attack_ms, release_ms, makeup_db) = match kind {
            FilterKind::Compressor(f) => (
                Curve::Compress {
                    threshold: f.threshold_db,
                    ratio: f.ratio,
                },
                f.attack_ms,
                f.release_ms,
                f.output_gain_db,
            ),
            FilterKind::Expander(f) => (
                Curve::Expand {
                    threshold: f.threshold_db,
                    ratio: f.ratio,
                },
                f.attack_ms,
                f.release_ms,
                f.output_gain_db,
            ),
            FilterKind::Limiter(f) => (
                Curve::Limit {
                    threshold: f.threshold_db,
                },
                0.0,
                f.release_ms,
                0.0,
            ),
            _ => return None,
        };
        Some(Self {
            curve,
            attack: if attack_ms > 0.0 {
                step(attack_ms)
            } else {
                1.0
            },
            release: step(release_ms),
            makeup: db_to_gain(makeup_db),
            envelope: 0.0,
        })
    }
}

impl Processor for DynamicsStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        for i in 0..frames(audio) {
            let level = peak(audio, i);
            let speed = if level > self.envelope {
                self.attack
            } else {
                self.release
            };
            self.envelope += (level - self.envelope) * speed;
            let db = gain_to_db(self.envelope);
            let change_db = match self.curve {
                Curve::Compress { threshold, ratio } => {
                    (db - threshold).max(0.0) * (1.0 / ratio - 1.0)
                }
                Curve::Expand { threshold, ratio } => {
                    ((db - threshold).min(0.0) * (ratio - 1.0)).max(-80.0)
                }
                Curve::Limit { threshold } => -(db - threshold).max(0.0),
            };
            let gain = db_to_gain(change_db) * self.makeup;
            audio.iter_mut().for_each(|plane| plane[i] *= gain);
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let Some(new) = Self::new(kind) else {
            return false;
        };
        *self = Self {
            envelope: self.envelope,
            ..new
        };
        true
    }
}

/// Speech denoising with RNNoise. Removes steady background noise such as fans well,
/// but not loud hiss.
struct DenoiseStage {
    strength: f32,
    channels: Vec<DenoiseChannel>,
}

struct DenoiseChannel {
    state: Box<DenoiseState<'static>>,
    /// The network returns sound one frame later. The original is delayed equally, so
    /// that both can be blended.
    delayed: Vec<f32>,
}

impl DenoiseStage {
    fn new(channels: usize, strength: f32) -> Self {
        let channels = (0..channels)
            .map(|_| DenoiseChannel {
                state: DenoiseState::new(),
                delayed: vec![0.0; BLOCK],
            })
            .collect();
        Self { strength, channels }
    }
}

impl Processor for DenoiseStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        const SCALE: f32 = 32768.0;
        const { assert!(BLOCK == DenoiseState::FRAME_SIZE) };
        let mut first: Option<(Vec<f32>, Vec<f32>)> = None;
        for (plane, channel) in audio.iter_mut().zip(&mut self.channels) {
            // Most microphones have one channel that arrives twice.
            if let Some((input, output)) = &first
                && *input == *plane
            {
                plane.copy_from_slice(output);
                continue;
            }
            let silent = |v: &[f32]| v.iter().all(|s| *s == 0.0);
            if silent(plane) && silent(&channel.delayed) {
                continue;
            }
            let input = plane.clone();
            for (chunk, dry) in plane.chunks_exact_mut(BLOCK).zip(input.chunks_exact(BLOCK)) {
                let scaled: Vec<f32> = dry.iter().map(|v| v * SCALE).collect();
                let mut clean = [0.0; BLOCK];
                channel.state.process_frame(&mut clean, &scaled);
                for i in 0..BLOCK {
                    let wet = clean[i] / SCALE;
                    chunk[i] = channel.delayed[i] + (wet - channel.delayed[i]) * self.strength;
                }
                channel.delayed.copy_from_slice(dry);
            }
            if first.is_none() {
                first = Some((input, plane.clone()));
            }
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let FilterKind::NoiseSuppression(f) = kind else {
            return false;
        };
        self.strength = f.strength;
        true
    }

    fn latency(&self) -> usize {
        BLOCK
    }
}

fn create(
    kind: &FilterKind,
    channels: usize,
    plugins: &PluginFactory,
) -> Result<Option<Box<dyn Processor>>> {
    Ok(Some(match kind {
        FilterKind::Gain(f) => {
            let gain = db_to_gain(f.db);
            Box::new(GainStage {
                target: gain,
                current: gain,
            })
        }
        FilterKind::HighPass(f) => {
            let state = vec![[0.0; 2]; channels];
            let mut stage = HighPassStage {
                b: [0.0; 3],
                a: [0.0; 2],
                state,
            };
            stage.tune(f.frequency_hz);
            Box::new(stage)
        }
        FilterKind::NoiseGate(f) => Box::new(GateStage {
            settings: f.clone(),
            level: 0.0,
            open: false,
            held: f32::MAX,
            gain: 0.0,
        }),
        FilterKind::NoiseSuppression(f) => Box::new(DenoiseStage::new(channels, f.strength)),
        FilterKind::Compressor(_) | FilterKind::Expander(_) | FilterKind::Limiter(_) => {
            match DynamicsStage::new(kind) {
                Some(stage) => Box::new(stage),
                None => return Ok(None),
            }
        }
        FilterKind::Plugin(f) => plugins(f, channels)?,
        FilterKind::ColorCorrection(_) | FilterKind::ChromaKey(_) | FilterKind::Sharpen(_) => {
            return Ok(None);
        }
    }))
}

struct Stage {
    id: FilterId,
    kind: FilterKind,
    processor: Box<dyn Processor>,
}

/// The enabled audio filters of a source, in order.
#[derive(Default)]
pub struct Chain {
    stages: Vec<Stage>,
    /// Filters that could not be created, with the reason.
    problems: Vec<(FilterId, String)>,
}

impl Chain {
    /// Adapts to changed settings. Filters that stay keep their inner state, so sound
    /// continues without clicks.
    pub fn configure(&mut self, filters: &[Filter], channels: usize, plugins: &PluginFactory) {
        let mut old = std::mem::take(&mut self.stages);
        self.problems.clear();
        for filter in filters.iter().filter(|f| f.enabled) {
            let known = old.iter().position(|s| s.id == filter.id);
            if let Some(mut stage) = known.map(|i| old.swap_remove(i))
                && (stage.kind == filter.kind || stage.processor.configure(&filter.kind))
            {
                stage.kind = filter.kind.clone();
                self.stages.push(stage);
                continue;
            }
            match create(&filter.kind, channels, plugins) {
                Ok(Some(processor)) => self.stages.push(Stage {
                    id: filter.id.clone(),
                    kind: filter.kind.clone(),
                    processor,
                }),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(filter = %filter.name, error = %e.log_line(), "filter is off");
                    self.problems.push((filter.id.clone(), e.message));
                }
            }
        }
    }

    /// Removes the filters of plugins, so that `configure` creates them again.
    pub fn remove_plugins(&mut self) {
        self.stages
            .retain(|s| !matches!(s.kind, FilterKind::Plugin(_)));
    }

    pub fn process(&mut self, audio: &mut Planes) {
        for stage in &mut self.stages {
            stage.processor.process(audio);
        }
        // A broken plugin or extreme settings must not damage the whole mix.
        for v in audio.iter_mut().flatten() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }

    /// Total delay in samples.
    pub fn latency(&self) -> usize {
        self.stages.iter().map(|s| s.processor.latency()).sum()
    }

    pub fn problems(&self) -> &[(FilterId, String)] {
        &self.problems
    }
}

/// Mixes all channels into every channel.
pub(crate) fn to_mono(audio: &mut Planes) {
    let channels = audio.len();
    if channels < 2 {
        return;
    }
    let mut mono = silence(1, frames(audio)).remove(0);
    for plane in audio.iter() {
        mono.iter_mut()
            .zip(plane)
            .for_each(|(m, v)| *m += v / channels as f32);
    }
    audio
        .iter_mut()
        .for_each(|plane| plane.copy_from_slice(&mono));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resample::tests::sine;

    fn no_plugins(_: &PluginFilter, _: usize) -> Result<Box<dyn Processor>> {
        Err(recadra_core::Error::not_found(
            "The plugin is not installed.",
        ))
    }

    fn chain(kinds: &[FilterKind]) -> Chain {
        let filters: Vec<Filter> = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| Filter {
                id: FilterId::from(format!("f{i}").as_str()),
                name: String::new(),
                enabled: true,
                kind: kind.clone(),
            })
            .collect();
        let mut chain = Chain::default();
        chain.configure(&filters, 2, &no_plugins);
        chain
    }

    /// Runs a tone with the given peak through a filter and returns the peak level of
    /// the settled output in decibels.
    fn level_after(chain: &mut Chain, frequency: f64, db: f32) -> f32 {
        let tone: Vec<f32> = sine(frequency, 48_000.0, 48_000)
            .iter()
            .map(|v| v * 2.0 * db_to_gain(db))
            .collect();
        let mut tail = 0f32;
        for (i, chunk) in tone.chunks(BLOCK).enumerate() {
            let mut audio = vec![chunk.to_vec(), chunk.to_vec()];
            chain.process(&mut audio);
            if i >= 80 {
                tail = audio.iter().flatten().fold(tail, |m, v| m.max(v.abs()));
            }
        }
        gain_to_db(tail)
    }

    #[track_caller]
    fn near(value: f32, want: f32, tolerance: f32) {
        assert!(
            (value - want).abs() <= tolerance,
            "{value} dB instead of {want} dB"
        );
    }

    #[test]
    fn gain_changes_the_level() {
        near(
            level_after(
                &mut chain(&[FilterKind::Gain(Gain { db: -12.0 })]),
                1000.0,
                -6.0,
            ),
            -18.0,
            0.1,
        );
        near(
            level_after(
                &mut chain(&[FilterKind::Gain(Gain { db: 6.0 })]),
                1000.0,
                -20.0,
            ),
            -14.0,
            0.1,
        );
    }

    #[test]
    fn the_high_pass_removes_rumble_only() {
        let filter = || {
            chain(&[FilterKind::HighPass(HighPass {
                frequency_hz: 100.0,
            })])
        };
        near(level_after(&mut filter(), 1000.0, -6.0), -6.0, 0.1);
        near(level_after(&mut filter(), 100.0, -6.0), -9.0, 0.3);
        // 12 dB less for each octave below.
        near(level_after(&mut filter(), 25.0, -6.0), -30.1, 1.0);
    }

    #[test]
    fn the_compressor_follows_its_ratio() {
        let settings = Compressor {
            ratio: 4.0,
            threshold_db: -20.0,
            attack_ms: 1.0,
            release_ms: 200.0,
            output_gain_db: 0.0,
        };
        let run = |db| {
            level_after(
                &mut chain(&[FilterKind::Compressor(settings.clone())]),
                1000.0,
                db,
            )
        };
        near(run(-30.0), -30.0, 0.2);
        // 16 dB over the threshold become 4 dB.
        near(run(-4.0), -16.0, 1.0);
        let louder = Compressor {
            output_gain_db: 6.0,
            ..settings.clone()
        };
        near(
            level_after(&mut chain(&[FilterKind::Compressor(louder)]), 1000.0, -30.0),
            -24.0,
            0.2,
        );
    }

    #[test]
    fn the_expander_lowers_quiet_sound() {
        let settings = Expander {
            ratio: 3.0,
            threshold_db: -40.0,
            attack_ms: 1.0,
            release_ms: 200.0,
            output_gain_db: 0.0,
        };
        let run = |db| {
            level_after(
                &mut chain(&[FilterKind::Expander(settings.clone())]),
                1000.0,
                db,
            )
        };
        near(run(-20.0), -20.0, 0.2);
        near(run(-50.0), -70.0, 1.5);
    }

    #[test]
    fn the_limiter_never_exceeds_its_ceiling() {
        let kind = FilterKind::Limiter(Limiter {
            threshold_db: -6.0,
            release_ms: 60.0,
        });
        let mut limiter = chain(&[kind]);
        // Sudden jumps from silence to full level, the hardest case.
        let mut top = 0f32;
        for block in 0..50 {
            let loud = if block % 5 == 0 { 1.5 } else { 0.01 };
            let plane: Vec<f32> = (0..BLOCK)
                .map(|i| if i % 7 < 3 { loud } else { -loud })
                .collect();
            let mut audio = vec![plane.clone(), plane];
            limiter.process(&mut audio);
            top = audio.iter().flatten().fold(top, |m, v| m.max(v.abs()));
        }
        assert!(top <= db_to_gain(-6.0) * 1.0001, "{}", gain_to_db(top));
        near(level_after(&mut limiter, 1000.0, -12.0), -12.0, 0.2);
    }

    #[test]
    fn the_gate_opens_and_closes() {
        let kind = FilterKind::NoiseGate(NoiseGate::default());
        near(
            level_after(&mut chain(std::slice::from_ref(&kind)), 1000.0, -60.0),
            -100.0,
            0.1,
        );
        let mut gate = chain(&[kind]);
        near(level_after(&mut gate, 1000.0, -20.0), -20.0, 0.1);
        // Between both thresholds it stays open, below it closes after a while.
        near(level_after(&mut gate, 1000.0, -41.0), -41.0, 0.1);
        near(level_after(&mut gate, 1000.0, -60.0), -100.0, 0.1);
    }

    /// Low, steady noise like that of a fan. The network was made for such sounds. It
    /// reacts slowly to white noise and leaves loud white noise unchanged.
    fn fan() -> impl FnMut() -> f32 {
        let (mut seed, mut last) = (1u32, 0f32);
        move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (seed >> 16) as f32 / 32768.0 - 1.0;
            last = last * 0.98 + white * 0.005;
            last
        }
    }

    #[test]
    fn noise_suppression_removes_noise() {
        let run = |strength: f32| {
            let mut noise = fan();
            let mut stage = chain(&[FilterKind::NoiseSuppression(NoiseSuppression { strength })]);
            assert_eq!(stage.latency(), BLOCK);
            let (mut before, mut after) = (0.0, 0.0);
            for i in 0..300 {
                let plane: Vec<f32> = (0..BLOCK).map(|_| noise()).collect();
                let mut audio = vec![plane.clone(), plane.clone()];
                stage.process(&mut audio);
                assert_eq!(audio[0], audio[1]);
                if i > 200 {
                    before += plane.iter().map(|v| v * v).sum::<f32>();
                    after += audio[0].iter().map(|v| v * v).sum::<f32>();
                }
            }
            10.0 * (after / before).log10()
        };
        let full = run(1.0);
        assert!(full < -30.0, "steady noise is only {full} dB lower");
        let none = run(0.0);
        assert!(
            none.abs() < 0.5,
            "strength 0 must not change anything: {none} dB"
        );
    }

    #[test]
    fn changing_settings_keeps_the_sound_going() {
        let filter = |db, enabled| Filter {
            id: FilterId::from("a"),
            name: String::new(),
            enabled,
            kind: FilterKind::Gain(Gain { db }),
        };
        let mut chain = Chain::default();
        chain.configure(&[filter(0.0, true)], 1, &no_plugins);
        let mut audio = vec![vec![1.0; BLOCK]];
        chain.process(&mut audio);
        chain.configure(&[filter(-20.0, true)], 1, &no_plugins);
        let mut audio = vec![vec![1.0; BLOCK]];
        chain.process(&mut audio);
        let steps = audio[0]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(audio[0][0] > 0.98 && steps < 0.01, "no sudden change");
        assert!((audio[0][BLOCK - 1] - 0.1).abs() < 0.15);
        chain.configure(&[filter(-20.0, false)], 1, &no_plugins);
        let mut audio = vec![vec![1.0; BLOCK]];
        chain.process(&mut audio);
        assert_eq!(audio[0][5], 1.0, "disabled filters do nothing");
    }

    #[test]
    fn a_missing_plugin_is_reported_and_skipped() {
        let kind = FilterKind::Plugin(PluginFilter {
            plugin_id: "x".into(),
            ..Default::default()
        });
        let mut chain = chain(&[kind, FilterKind::Gain(Gain { db: -6.0 })]);
        assert_eq!(chain.problems().len(), 1);
        assert!(chain.problems()[0].1.contains("not installed"));
        near(level_after(&mut chain, 1000.0, -6.0), -12.0, 0.1);
    }

    #[test]
    fn mono_averages_the_channels() {
        let mut audio = vec![vec![1.0, 0.0], vec![0.0, 0.5]];
        to_mono(&mut audio);
        assert_eq!(audio, vec![vec![0.5, 0.25], vec![0.5, 0.25]]);
    }
}
