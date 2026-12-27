//! Shared building blocks for every Recadra crate.
//!
//! This crate holds no device access and no I/O. It defines the error type, the
//! media clock, frame rates, geometry, ids and a few small synchronisation
//! helpers that the other crates agree on.

pub mod clock;
pub mod color;
pub mod error;
pub mod fps;
pub mod geometry;
pub mod ids;
pub mod language;
pub mod status;
pub mod sync;
pub mod thread;

pub use clock::{Timestamp, now};
pub use color::Rgba;
pub use error::{Context, Error, ErrorKind, Result};
pub use fps::FrameRate;
pub use geometry::{Affine2, Rect, Size, Vec2};
pub use ids::{CollectionId, FilterId, ItemId, ProfileId, RecordingId, SceneId, SourceId};
pub use language::{Language, said, set_language};
pub use status::InputStatus;
pub use sync::CancelToken;

/// Product name shown to users.
pub const APP_NAME: &str = "Recadra";

/// Name of the data folders, the same as `identifier` in `src-tauri/tauri.conf.json`. The
/// uninstaller deletes folders with this name if the user wants that.
pub const APP_ID: &str = "dev.recadra.desktop";

/// Name of the program until version 0.2.0. Only used to take over what it stored.
pub const FORMER_NAME: &str = "Rift Studio";

/// Name of the data folders until version 0.2.0.
pub const FORMER_ID: &str = "dev.riftstudio.desktop";

/// Application version, taken from the workspace manifest.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
