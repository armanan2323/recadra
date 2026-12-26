//! Audio engine.
//!
//! Devices write into a [`Timeline`], a ring buffer whose samples have positions on
//! the media clock. The [`Mixer`] reads all timelines in blocks of 10 ms, slightly in
//! the past, so every source had time to deliver. Reading resamples by tiny amounts,
//! which keeps devices with slightly different clocks in sync with the video.
//!
//! Inside the engine all sound is 32-bit float at 48 kHz, one buffer per channel.

pub mod capture;
pub mod dsp;
pub mod levels;
pub mod mixer;
pub mod monitor;
pub mod resample;
pub mod timeline;
mod wasapi;

pub use capture::{ActiveDevice, DeviceCapture};
pub use dsp::{Chain, PluginFactory, Processor};
pub use levels::{Level, LevelReport, SourceLevel};
pub use mixer::{InputOrigin, MixBlock, MixInput, Mixer, MixerStats, MonitorTarget};
pub use resample::Converter;
pub use timeline::Timeline;

/// Internal sample rate.
pub const SAMPLE_RATE: u32 = 48_000;

/// Samples per channel in one mixer block, 10 ms.
pub const BLOCK: usize = 480;

/// Duration of one block in nanoseconds.
pub const BLOCK_NS: i64 = 10_000_000;

/// One buffer per channel.
pub type Planes = Vec<Vec<f32>>;

pub(crate) fn silence(channels: usize, frames: usize) -> Planes {
    vec![vec![0.0; frames]; channels]
}

/// Converts a sample count to nanoseconds.
pub(crate) fn samples_to_ns(samples: f64) -> f64 {
    samples * 1e9 / SAMPLE_RATE as f64
}

pub(crate) fn ns_to_samples(ns: f64) -> f64 {
    ns * SAMPLE_RATE as f64 / 1e9
}
