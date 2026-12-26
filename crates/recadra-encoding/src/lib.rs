//! From finished pictures and sound to files.
//!
//! A [`Session`] owns the encoders of one output. It runs on its own threads and hands
//! encoded packets to a [`PacketSink`], such as [`FileSink`] for recordings or a
//! [`ReplayBuffer`], which keeps the last seconds in memory.

pub mod catalog;
pub mod clip;
pub mod detect;
pub mod jobs;
pub mod recording;
pub mod replay;
pub mod schedule;
pub mod session;
pub mod settings;

pub use catalog::{ENCODERS, EncoderFamily, EncoderInfo, find_encoder};
pub use clip::{ClipPicture, ClipSettings, ClipSource, StillPicture, clip_source, still_picture};
pub use detect::{EncoderReport, EncoderState, detect, probe_encoder, sort_by_preference};
pub use jobs::{Job, JobState, create_clip, remux_recording, repair_recording};
pub use recording::{DiskLimits, FileSink, FileSinkConfig, FileState};
pub use replay::{ReplayBuffer, ReplayContent, ReplayLimits};
pub use schedule::Schedule;
pub use session::{
    AudioConfig, AudioTrack, Outcome, PacketSink, Session, SessionConfig, SessionStatus,
    StreamInfo, VideoConfig,
};
pub use settings::{OutputFormat, Purpose, video_params};
