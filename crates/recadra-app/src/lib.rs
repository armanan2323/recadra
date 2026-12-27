//! The application without its window.
//!
//! [`Studio`] owns the settings, scenes, engine, recorder, replay and stream. The user interface
//! sends typed commands through [`call`] and receives an [`AppEvent`] whenever something
//! changes. It asks for measurements such as sound levels itself, so that a busy window
//! never builds up a backlog.

mod background;
mod clips;
mod command;
mod edit;
mod event;
mod former;
mod history;
mod hotkeys;
mod outputs;
mod plugins;
mod projects;
mod report;
mod shell;
pub mod signal;
mod studio;

pub use command::call;
pub use edit::{Edit, Edited};
pub use event::{
    AppEvent, AppInfo, AppStatus, Change, EncoderOverview, JobInfo, JobKind, Notice, NoticeAction,
    NoticeLevel, ProfileState, SceneState, Snapshot,
};
pub use projects::delete_stream_keys;
pub use report::FileChoice;
pub use shell::{on_session_end, show_error, windows_language};
pub use signal::Signal;
pub use studio::{Activity, FileFilter, Host, Options, Probe, Studio};
