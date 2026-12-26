//! Windowed-sinc interpolation.

use std::sync::LazyLock;

use crate::{Planes, SAMPLE_RATE};

/// Positions between two samples for which coefficients are stored. Values in between
/// are interpolated.
const PHASES: usize = 256;

/// A low-pass filter that can be evaluated between samples.
pub struct Kernel {
    taps: usize,
    /// `PHASES + 1` rows of `taps` coefficients.
    table: Vec<f32>,
}

/// Modified Bessel function of the first kind, needed by the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

impl Kernel {
    /// `cutoff` is relative to the sample rate, 0.5 keeps everything.
    pub fn new(taps: usize, cutoff: f64) -> Self {
        const BETA: f64 = 8.0;
        let half = taps as f64 / 2.0;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|k| {
                    // Distance from the wanted position to sample k.
                    let x = k as f64 - (half - 1.0) - fraction;
                    let t = (x / half).clamp(-1.0, 1.0);
                    let window = bessel_i0(BETA * (1.0 - t * t).sqrt()) / bessel_i0(BETA);
                    let angle = std::f64::consts::TAU * cutoff * x;
                    let sinc = if x.abs() < 1e-9 {
                        1.0
                    } else {
                        angle.sin() / angle
                    };
                    2.0 * cutoff * sinc * window
                })
                .collect();
            // Every phase must pass constant signals unchanged.
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|c| (c / sum) as f32));
        }
        Self { taps, table }
    }

    /// For playback at almost the original speed.
    pub fn drift() -> &'static Kernel {
        static KERNEL: LazyLock<Kernel> = LazyLock::new(|| Kernel::new(32, 0.5));
        &KERNEL
    }

    /// Samples needed before and including the integer position.
    pub fn before(&self) -> usize {
        self.taps / 2
    }

    /// Samples needed after the integer position.
    pub fn after(&self) -> usize {
        self.taps / 2
    }

    /// Value at `fraction` (0 to 1) after sample `before() - 1` of the window.
    pub fn at(&self, window: &[f32], fraction: f64) -> f32 {
        let position = fraction * PHASES as f64;
        let row = (position as usize).min(PHASES - 1);
        let blend = (position - row as f64) as f32;
        let a = &self.table[row * self.taps..][..self.taps];
        let b = &self.table[(row + 1) * self.taps..][..self.taps];
        let window = &window[..self.taps];
        let mut sum = 0.0;
        for i in 0..self.taps {
            sum += window[i] * (a[i] + (b[i] - a[i]) * blend);
        }
        sum
    }
}

/// Converts a continuous 48 kHz signal to another sample rate.
pub struct Converter {
    kernel: Kernel,
    /// Input samples per output sample.
    step: f64,
    /// Position of the next output sample relative to the start of `history`.
    position: f64,
    history: Planes,
}

impl Converter {
    pub fn new(channels: usize, output_rate: u32) -> Self {
        let step = SAMPLE_RATE as f64 / output_rate as f64;
        let kernel = Kernel::new(64, 0.5 * (1.0 / step).min(1.0) * 0.98);
        // Starts with silence, so that the first output sample matches the first input.
        let before = kernel.before() - 1;
        Self {
            position: before as f64,
            kernel,
            step,
            history: vec![vec![0.0; before]; channels],
        }
    }

    /// Consumes input and appends all output samples that can be computed.
    pub fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>]) {
        for (history, new) in self.history.iter_mut().zip(input) {
            history.extend_from_slice(new);
        }
        let available = self.history.first().map_or(0, Vec::len);
        let (before, after) = (self.kernel.before() - 1, self.kernel.after());
        let start = self.position;
        let mut position = start;
        for (history, out) in self.history.iter().zip(output) {
            position = start;
            while position as usize + after < available {
                let whole = position as usize;
                let window = &history[whole - before..];
                out.push(self.kernel.at(window, position - whole as f64));
                position += self.step;
            }
        }
        // Keeps only what the next call needs.
        let drop = (position as usize - before).min(available);
        for history in &mut self.history {
            history.drain(..drop);
        }
        self.position = position - drop as f64;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sine(frequency: f64, rate: f64, count: usize) -> Vec<f32> {
        (0..count)
            .map(|i| (std::f64::consts::TAU * frequency * i as f64 / rate).sin() as f32 * 0.5)
            .collect()
    }

    /// Level of everything except the expected sine wave, relative to it.
    pub fn noise_db(signal: &[f32], frequency: f64, rate: f64) -> f64 {
        let w = std::f64::consts::TAU * frequency / rate;
        let n = signal.len() as f64;
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in signal.iter().enumerate() {
            s += *v as f64 * (w * i as f64).sin();
            c += *v as f64 * (w * i as f64).cos();
        }
        let (s, c) = (s * 2.0 / n, c * 2.0 / n);
        let mut rest = 0.0;
        for (i, v) in signal.iter().enumerate() {
            let e = *v as f64 - s * (w * i as f64).sin() - c * (w * i as f64).cos();
            rest += e * e;
        }
        10.0 * (rest / n / ((s * s + c * c) / 2.0)).log10()
    }

    #[test]
    fn whole_positions_are_exact() {
        let kernel = Kernel::drift();
        let window: Vec<f32> = (0..32).map(|i| (i * i) as f32).collect();
        let value = kernel.at(&window, 0.0);
        assert!((value - window[15]).abs() < 1e-3, "{value}");
    }

    #[test]
    fn conversion_to_44100_is_clean() {
        for frequency in [100.0, 1000.0, 10_000.0, 18_000.0] {
            let mut converter = Converter::new(1, 44_100);
            let mut out = vec![Vec::new()];
            // Uneven chunks, like in practice.
            for chunk in sine(frequency, 48_000.0, 48_000).chunks(700) {
                converter.process(&[chunk.to_vec()], &mut out);
            }
            let out = &out[0];
            assert!(
                (out.len() as i64 - 44_100).abs() < 40,
                "{} samples",
                out.len()
            );
            // Half a second holds a whole number of periods of every test tone.
            let noise = noise_db(&out[1000..][..22_050], frequency, 44_100.0);
            assert!(noise < -75.0, "{frequency} Hz: {noise} dB");
        }
        // Content that does not fit into the lower rate must not fold back.
        let mut converter = Converter::new(1, 44_100);
        let mut out = vec![Vec::new()];
        converter.process(&[sine(23_500.0, 48_000.0, 48_000)], &mut out);
        let peak = out[0][200..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.005, "{peak}");
    }

    #[test]
    fn the_converter_does_not_shift_the_signal() {
        let mut input = vec![0.0; 4800];
        input[480] = 1.0;
        let mut converter = Converter::new(1, 44_100);
        let mut out = vec![Vec::new()];
        converter.process(&[input], &mut out);
        let peak = (0..out[0].len())
            .max_by(|a, b| out[0][*a].total_cmp(&out[0][*b]))
            .unwrap();
        assert_eq!(peak, 441);
    }
}
