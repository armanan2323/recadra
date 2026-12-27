//! What the user interface learns from the application.

use recadra_core::{Language, RecordingId};
use recadra_diagnostics::SystemLoad;
use recadra_encoding::{EncoderReport, JobState};
use recadra_engine::{EngineStatus, RecorderStatus, ReplayStatus};
use recadra_ffmpeg::FfmpegInfo;
use recadra_hotkeys::HotkeyProblem;
use recadra_plugins::PluginInfo;
use recadra_project::{AppSettings, Library, NamedEntry, Profile, StreamServer};
use recadra_scenes::SceneCollection;
use recadra_streaming::StreamerStatus;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AppInfo {
    pub version: String,
    /// The language of Windows, as far as the program speaks it.
    pub system_language: Language,
    /// All data is kept next to the program.
    pub portable: bool,
    pub ffmpeg: Option<FfmpegInfo>,
    /// Why FFmpeg is missing, which makes recording and streaming impossible.
    pub ffmpeg_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProfileState {
    pub profile: Profile,
    /// Servers whose stream key is stored in Windows. The keys themselves are never shown.
    pub stream_keys_saved: Vec<StreamServer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SceneState {
    pub collection: SceneCollection,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[ts(export)]
pub struct EncoderOverview {
    /// The encoders are being tested, and the list is not complete yet.
    pub testing: bool,
    pub reports: Vec<EncoderReport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// What the user can do about a notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum NoticeAction {
    RevealRecording {
        recording: RecordingId,
    },
    RepairRecording {
        recording: RecordingId,
    },
    /// Shows a file that Recadra has just created, such as a screenshot.
    RevealFile {
        file: u32,
    },
}

/// A message for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Notice {
    pub level: NoticeLevel,
    pub message: String,
    /// Technical detail for those who want to know more.
    pub detail: Option<String>,
    pub action: Option<NoticeAction>,
}

/// Something that changed. The new state is always complete.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
#[ts(export)]
pub enum Change {
    Settings(Box<AppSettings>),
    Profile(Box<ProfileState>),
    Profiles(Vec<NamedEntry>),
    Scenes(Box<SceneState>),
    Collections(Vec<NamedEntry>),
    Library(Library),
    Encoders(EncoderOverview),
    Plugins(Vec<PluginInfo>),
    Hotkeys(Vec<HotkeyProblem>),
    /// Audio devices were added, removed or chosen as default.
    Devices,
    Notice(Notice),
    /// The window should close, but there is work in progress.
    CloseRequested,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AppEvent {
    /// Grows with every event. Events that are older than a snapshot can be ignored.
    pub revision: u64,
    pub change: Change,
}

/// Everything the user interface needs at the start.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Snapshot {
    pub revision: u64,
    pub app: AppInfo,
    pub settings: AppSettings,
    pub profile: ProfileState,
    pub profiles: Vec<NamedEntry>,
    pub scenes: SceneState,
    pub collections: Vec<NamedEntry>,
    pub library: Library,
    pub encoders: EncoderOverview,
    pub plugins: Vec<PluginInfo>,
    pub hotkeys: Vec<HotkeyProblem>,
    /// Messages from before the window was ready.
    pub notices: Vec<Notice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum JobKind {
    /// Copies a recording into an MP4 file.
    Convert,
    Repair,
    /// Creates a file with a part of a recording.
    Clip,
}

/// Work on a recording in the background.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct JobInfo {
    pub id: u32,
    pub kind: JobKind,
    pub recording: RecordingId,
    pub state: JobState,
}

/// Measurements that change all the time.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AppStatus {
    pub engine: EngineStatus,
    pub recorder: RecorderStatus,
    pub streamer: StreamerStatus,
    pub replay: ReplayStatus,
    pub load: Option<SystemLoad>,
    /// Free space on the drive for recordings.
    pub free_bytes: Option<u64>,
    pub jobs: Vec<JobInfo>,
}
