//! Runs a scene collection: opens sources, composes pictures, mixes sound, shows the
//! preview and feeds recordings and streams.

mod engine;
mod graphics;
mod media;
mod outputs;
pub mod recorder;
pub mod replay;
pub mod runner;
mod sources;

pub use engine::{AudioSpec, Engine, EngineOptions, EngineStatus, Output, OutputRequest};
pub use graphics::{GraphicsStatus, Screenshot};
pub use media::{MediaControl, MediaPhase, MediaStatus};
pub use recorder::{
    Recorder, RecorderPhase, RecorderStatus, RecordingEvent, RecordingRequest, RecordingStatus,
};
pub use replay::{Replay, ReplayPhase, ReplayStatus};
pub use sources::SourceState;
