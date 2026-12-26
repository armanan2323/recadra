//! Everything Recadra stores on disk.
//!
//! Data is kept as versioned JSON documents rather than in a database. Profiles
//! and scene collections are small, are edited as a whole, and users expect to
//! copy, export and inspect them. The recordings list is capped, so an index would
//! bring no measurable benefit.

pub mod atomic;
pub mod document;
pub mod filename;
pub mod library;
pub mod paths;
pub mod profile;
pub mod settings;
pub mod store;

pub use filename::{FilenameContext, FilenameTemplate, unique_path};
pub use library::{Library, RecordingEntry, RecordingState, RecordingVideo};
pub use paths::{AppPaths, default_recordings_dir};
pub use profile::{
    AudioCodec, AudioMixSettings, ChannelLayout, ColorRangeSetting, ColorSpaceSetting, Container,
    EncoderPreset, Profile, RateControl, ReconnectSettings, RecordingSettings, SecondServer,
    StreamServer, StreamSettings, VideoCodec, VideoEncoderSettings, VideoSettings,
};
pub use settings::{AppSettings, HotkeyAction, HotkeyBinding, HotkeyScope, Theme, WindowPlacement};
pub use store::{NamedEntry, ProjectStore};
