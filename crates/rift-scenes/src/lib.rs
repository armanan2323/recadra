//! The scene model.
//!
//! A [`SceneCollection`] owns sources and scenes. A scene places sources through
//! [`SceneItem`]s, so one source can appear in several scenes while the device
//! behind it is opened only once.
//!
//! Everything here is plain data plus validated editing operations. No device or
//! file access happens in this crate.
#![forbid(unsafe_code)]

pub mod collection;
pub mod filter;
pub mod source;
pub mod transform;

pub use collection::{
    DuplicateMode, MoveTo, Scene, SceneCollection, SceneItem, TransitionKind, TransitionSettings,
};
pub use filter::{Filter, FilterKind, FilterTarget};
pub use source::{
    AudioSettings, CameraFormat, CaptureMethod, FontStyle, GameCaptureMode, MediaSettings,
    MonitorMode, Source, SourceKind, SourceTypeId, TextAlign, TextSettings, TextVerticalAlign,
    WindowMatch, WindowTarget,
};
pub use transform::{Align, Bounds, BoundsMode, Crop, ScaleFilter, Transform};
