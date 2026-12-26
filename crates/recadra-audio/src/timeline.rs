//! Ring buffer whose samples have positions on the media clock.

use parking_lot::Mutex;
use recadra_core::Timestamp;

use crate::resample::Kernel;
use crate::{Planes, SAMPLE_RATE, ns_to_samples, samples_to_ns, silence};

/// Samples per channel, about 2.7 seconds.
const CAPACITY: usize = 1 << 17;

/// Differences between a packet's time and the expected time that count as a gap.
/// Smaller ones are measurement noise.
const JUMP_NS: f64 = 20_000_000.0;

/// Share of a new measurement in the estimates of the device clock's offset and speed.
/// With 10 ms packets they settle within a few seconds.
const OFFSET_GAIN: f64 = 0.01;
const SPEED_GAIN: f64 = OFFSET_GAIN * OFFSET_GAIN / 4.0;

/// Packets before the speed is estimated. Until then the offset is an average.
const WARM_UP: u32 = 50;

/// Written by one producer, such as a device thread, and read by the mixer.
pub struct Timeline {
    ring: Mutex<Ring>,
    channels: usize,
}

struct Ring {
    planes: Planes,
    /// Index of the next sample to be written.
    write: i64,
    /// Estimated time of sample 0 in nanoseconds.
    origin: f64,
    /// Change of `origin` per sample, because the device clock is too fast or slow.
    slope: f64,
    /// Samples since the last packet with a time.
    untimed: usize,
    /// Packets since the start. Zero means that `origin` is unknown.
    packets: u32,
}

impl Timeline {
    pub fn new(channels: usize) -> Self {
        Self {
            ring: Mutex::new(Ring {
                planes: silence(channels, CAPACITY),
                write: 0,
                origin: 0.0,
                slope: 0.0,
                untimed: 0,
                packets: 0,
            }),
            channels,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Appends samples. `time` belongs to the first one. Without it, the samples follow
    /// the previous ones. `sample` returns the value for a channel and frame.
    pub fn push(
        &self,
        time: Option<Timestamp>,
        frames: usize,
        sample: impl Fn(usize, usize) -> f32,
    ) {
        let mut ring = self.ring.lock();
        let ring = &mut *ring;
        if let Some(time) = time {
            let time = time.as_ns() as f64;
            let passed = std::mem::take(&mut ring.untimed) as f64;
            ring.origin += ring.slope * passed;
            let expected = ring.origin + samples_to_ns(ring.write as f64);
            let error = time - expected;
            if ring.packets == 0 {
                ring.origin = time - samples_to_ns(ring.write as f64);
            } else if error > JUMP_NS {
                // Nothing was delivered for a while. The gap becomes silence.
                let missing = ns_to_samples(error).round() as i64;
                for plane in &mut ring.planes {
                    for i in 0..missing.min(CAPACITY as i64) {
                        plane[(ring.write + i) as usize % CAPACITY] = 0.0;
                    }
                }
                ring.write += missing;
            } else if error < -JUMP_NS {
                // Readers notice the new origin and skip.
                ring.origin += error;
            } else {
                ring.origin += error * (1.0 / (ring.packets as f64 + 1.0)).max(OFFSET_GAIN);
                if ring.packets > WARM_UP && passed > 0.0 {
                    ring.slope += error * SPEED_GAIN / passed;
                }
            }
            ring.packets = ring.packets.saturating_add(1);
        }
        for (channel, plane) in ring.planes.iter_mut().enumerate() {
            for i in 0..frames {
                plane[(ring.write + i as i64) as usize % CAPACITY] = sample(channel, i);
            }
        }
        ring.write += frames as i64;
        ring.untimed += frames;
    }

    /// Forgets everything, for example after seeking in a file.
    pub fn reset(&self) {
        let mut ring = self.ring.lock();
        (ring.packets, ring.slope, ring.untimed) = (0, 0.0, 0);
        for plane in &mut ring.planes {
            plane.fill(0.0);
        }
    }

    /// Time up to which samples are available.
    pub fn end(&self) -> Option<Timestamp> {
        let ring = self.ring.lock();
        (ring.packets > 0)
            .then(|| Timestamp((ring.origin + samples_to_ns(ring.write as f64)) as i64))
    }
}

/// How much of a requested block was available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// Nothing. The block is silent.
    Empty,
    /// The end is missing and silent.
    Partial,
    Full,
}

/// Reads a timeline at the speed of the media clock.
pub struct Reader {
    /// Index of the next sample, with a fraction.
    position: f64,
    synced: bool,
    scratch: Vec<f32>,
}

/// Position errors above this are corrected by a jump, smaller ones by speed.
const HARD_SYNC: f64 = 1440.0;

/// Largest change of speed. Not audible as a change of pitch.
const MAX_SPEED_CHANGE: f64 = 0.005;

impl Default for Reader {
    fn default() -> Self {
        Self {
            position: 0.0,
            synced: false,
            scratch: Vec::new(),
        }
    }
}

impl Reader {
    /// Fills `out`, whose first sample shall be the one from `time`.
    pub fn read(&mut self, timeline: &Timeline, time: Timestamp, out: &mut [Vec<f32>]) -> Fill {
        let frames = out.first().map_or(0, Vec::len);
        let ring = timeline.ring.lock();
        if ring.packets == 0 {
            self.synced = false;
            out.iter_mut().for_each(|plane| plane.fill(0.0));
            return Fill::Empty;
        }
        let target = ns_to_samples(time.as_ns() as f64 - ring.origin);
        let error = target - self.position;
        let mut speed = 1.0;
        if !self.synced || error.abs() > HARD_SYNC {
            // A whole position keeps samples unchanged while the clocks agree.
            self.position = target.round();
            self.synced = true;
        } else {
            // Follows the device clock and corrects the remaining error within a second.
            let change = error / SAMPLE_RATE as f64 - ring.slope / samples_to_ns(1.0);
            speed += change.clamp(-MAX_SPEED_CHANGE, MAX_SPEED_CHANGE);
        }
        let kernel = Kernel::drift();
        let start = self.position.floor() as i64 - (kernel.before() as i64 - 1);
        let last = (self.position + frames as f64 * speed).floor() as i64;
        let len = (last - start) as usize + kernel.after() + 1;
        for (channel, plane) in out.iter_mut().enumerate() {
            let Some(source) = ring.planes.get(channel) else {
                plane.fill(0.0);
                continue;
            };
            self.scratch.clear();
            self.scratch.extend((start..start + len as i64).map(|i| {
                let known = i >= 0 && i < ring.write && i >= ring.write - CAPACITY as i64;
                if known {
                    source[i as usize % CAPACITY]
                } else {
                    0.0
                }
            }));
            for (n, value) in plane.iter_mut().enumerate() {
                let position = self.position + n as f64 * speed;
                let whole = position.floor();
                let window =
                    &self.scratch[(whole as i64 - self.position.floor() as i64) as usize..];
                *value = kernel.at(window, position - whole);
            }
        }
        let first = self.position;
        self.position += frames as f64 * speed;
        if first >= ring.write as f64 {
            Fill::Empty
        } else if self.position > ring.write as f64 {
            Fill::Partial
        } else {
            Fill::Full
        }
    }

    /// Forgets the position, so that the next read starts exactly at its time.
    pub fn reset(&mut self) {
        self.synced = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BLOCK;
    use crate::resample::tests::noise_db;

    const T0: i64 = 1_000_000_000_000;

    /// Simulates a device whose clock runs at `rate` samples per real second and whose
    /// timestamps jitter, read by a mixer for `seconds`.
    fn run(rate: f64, jitter_ns: i64, seconds: usize) -> Vec<f32> {
        let timeline = Timeline::new(1);
        let mut reader = Reader::default();
        let mut out = Vec::new();
        let mut sent = 0usize;
        for block in 0..seconds * 100 {
            // The device is 50 ms ahead of the reader.
            while (sent as f64) < (block as f64 + 6.0) * 0.01 * rate {
                let time = T0 + (sent as f64 * 1e9 / rate) as i64;
                let noise = if (sent / 480).is_multiple_of(2) {
                    jitter_ns
                } else {
                    -jitter_ns
                };
                timeline.push(Some(Timestamp(time + noise)), 480, |_, i| {
                    // 1 kHz in real time, whatever the device clock does.
                    let t = (sent + i) as f64 / rate;
                    (std::f64::consts::TAU * 1000.0 * t).sin() as f32 * 0.5
                });
                sent += 480;
            }
            let mut planes = vec![vec![0.0; BLOCK]];
            reader.read(
                &timeline,
                Timestamp(T0 + block as i64 * 10_000_000),
                &mut planes,
            );
            out.extend(&planes[0]);
        }
        out
    }

    #[test]
    fn matching_clocks_copy_samples_exactly() {
        let out = run(48_000.0, 0, 1);
        for (i, v) in out.iter().enumerate() {
            let want = (std::f64::consts::TAU * 1000.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
            assert!((v - want).abs() < 1e-3, "sample {i}: {v} instead of {want}");
        }
    }

    #[test]
    fn clock_drift_and_jitter_are_inaudible() {
        for rate in [48_000.0 * 1.0003, 48_000.0 * 0.9997] {
            let out = run(rate, 300_000, 20);
            // After settling the output is a clean 1 kHz tone on the media clock.
            let tail = &out[out.len() - 48_000..];
            let noise = noise_db(tail, 1000.0, 48_000.0);
            assert!(noise < -45.0, "{rate}: {noise} dB");
            // It is also in phase, so video and audio stay together.
            let i = out.len() - 48_000;
            let want: Vec<f32> = (i..i + 48)
                .map(|i| (std::f64::consts::TAU * 1000.0 * i as f64 / 48_000.0).sin() as f32 * 0.5)
                .collect();
            let error = tail[..48]
                .iter()
                .zip(&want)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(error < 0.05, "{rate}: off by {error}");
        }
    }

    #[test]
    fn gaps_become_silence_at_the_right_place() {
        let timeline = Timeline::new(1);
        timeline.push(Some(Timestamp(T0)), 480, |_, _| 1.0);
        // The next packet starts 90 ms later.
        timeline.push(Some(Timestamp(T0 + 100_000_000)), 480, |_, _| 1.0);
        let mut reader = Reader::default();
        let mut sums = Vec::new();
        for block in 0..11 {
            let mut out = vec![vec![0.0; BLOCK]];
            reader.read(&timeline, Timestamp(T0 + block * 10_000_000), &mut out);
            sums.push(out[0][100..380].iter().sum::<f32>());
        }
        assert!(
            (sums[0] - 280.0).abs() < 1.0 && (sums[10] - 280.0).abs() < 1.0,
            "{sums:?}"
        );
        assert!(sums[1..10].iter().all(|s| s.abs() < 1e-3), "{sums:?}");
    }

    #[test]
    fn missing_data_is_reported() {
        let timeline = Timeline::new(2);
        let mut reader = Reader::default();
        let mut out = silence(2, BLOCK);
        assert_eq!(reader.read(&timeline, Timestamp(T0), &mut out), Fill::Empty);
        timeline.push(Some(Timestamp(T0)), 700, |_, _| 0.5);
        assert_eq!(reader.read(&timeline, Timestamp(T0), &mut out), Fill::Full);
        assert_eq!(
            reader.read(&timeline, Timestamp(T0 + 10_000_000), &mut out),
            Fill::Partial
        );
        assert_eq!(
            reader.read(&timeline, Timestamp(T0 + 20_000_000), &mut out),
            Fill::Empty
        );
        assert_eq!(timeline.end(), Some(Timestamp(T0 + 14_583_333)));
        timeline.reset();
        assert_eq!(timeline.end(), None);
    }

    #[test]
    fn old_data_is_overwritten() {
        let timeline = Timeline::new(1);
        for i in 0..1000 {
            timeline.push(Some(Timestamp(T0 + i * 10_000_000)), 480, |_, _| 1.0);
        }
        let mut reader = Reader::default();
        let mut out = vec![vec![9.0; BLOCK]];
        reader.read(&timeline, Timestamp(T0), &mut out);
        assert!(out[0].iter().all(|v| *v == 0.0), "ten seconds ago is gone");
        reader.read(&timeline, Timestamp(T0 + 9_000_000_000), &mut out);
        assert!((out[0][200] - 1.0).abs() < 1e-3);
    }
}
