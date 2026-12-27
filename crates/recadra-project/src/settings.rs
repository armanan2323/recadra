//! Application-wide settings that do not depend on a profile.

use recadra_core::{CollectionId, Error, Language, ProfileId, Result, SceneId, SourceId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

/// What a hotkey does.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum HotkeyAction {
    StartRecording,
    StopRecording,
    ToggleRecording,
    TogglePause,
    StartStreaming,
    StopStreaming,
    ToggleStreaming,
    Mute { source: SourceId },
    Unmute { source: SourceId },
    ToggleMute { source: SourceId },
    SwitchScene { scene: SceneId },
    NextScene,
    PreviousScene,
    Screenshot,
    ToggleReplay,
    SaveReplay,
}

/// Where a hotkey works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HotkeyScope {
    /// Also while another program is in front.
    #[default]
    Global,
    /// Only while Recadra is in front.
    Application,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HotkeyBinding {
    pub action: HotkeyAction,
    /// Key combination such as `Ctrl+Shift+F9`.
    pub keys: String,
    #[serde(default)]
    pub scope: HotkeyScope,
}

/// Position of the main window in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AppSettings {
    pub active_profile: Option<ProfileId>,
    pub active_collection: Option<CollectionId>,
    /// `None` follows Windows.
    pub language: Option<Language>,
    pub theme: Theme,

    /// Ask before starting or stopping a stream.
    pub confirm_streaming: bool,
    /// Ask before stopping a recording.
    pub confirm_stop_recording: bool,
    /// Keep Recadra's own window out of display captures, which avoids an
    /// endless mirror effect.
    pub hide_from_capture: bool,

    pub preview_enabled: bool,
    pub snapping: bool,
    /// Distance in canvas pixels at which edges snap together.
    pub snap_distance: u32,

    /// Playback device for monitoring. `None` turns monitoring off, and an empty text
    /// follows the default device of Windows.
    pub monitor_device_id: Option<String>,
    pub monitor_device_name: String,

    /// Adapter name used for capture and composition. `None` chooses one.
    pub graphics_adapter: Option<String>,
    /// Folder with FFmpeg DLLs. `None` uses the included build.
    pub ffmpeg_dir: Option<String>,
    /// Use an FFmpeg found on `PATH` when no other is available.
    pub allow_path_ffmpeg: bool,

    /// Warn when the recording drive has less free space than this.
    pub disk_warning_mb: u32,
    /// Stop recording at this limit, so that the file can still be finalized.
    pub disk_stop_mb: u32,

    /// Play a sound when a replay is switched on or off and when it was saved.
    pub replay_sounds: bool,
    /// The same for recordings and streams.
    pub output_sounds: bool,

    pub hotkeys: Vec<HotkeyBinding>,
    /// Ids of plugins the user has switched on.
    pub enabled_plugins: Vec<String>,
    pub setup_finished: bool,
    pub window: Option<WindowPlacement>,
    /// Name of the newest crash report that the user knows about.
    pub last_crash_report: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            active_profile: None,
            active_collection: None,
            language: None,
            theme: Theme::Dark,
            confirm_streaming: true,
            confirm_stop_recording: false,
            hide_from_capture: true,
            preview_enabled: true,
            snapping: true,
            snap_distance: 10,
            monitor_device_id: None,
            monitor_device_name: String::new(),
            graphics_adapter: None,
            ffmpeg_dir: None,
            allow_path_ffmpeg: true,
            disk_warning_mb: 5_000,
            disk_stop_mb: 500,
            replay_sounds: true,
            output_sounds: false,
            hotkeys: Vec::new(),
            enabled_plugins: Vec::new(),
            setup_finished: false,
            window: None,
            last_crash_report: None,
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<()> {
        if self.disk_stop_mb < 100 {
            return Err(Error::invalid(
                "Recording must stop with at least 100 MB left, or the file cannot be finalized.",
            ));
        }
        if self.disk_warning_mb < self.disk_stop_mb {
            return Err(Error::invalid(
                "The disk space warning must come before the limit that stops recording.",
            ));
        }
        if self.snap_distance > 200 {
            return Err(Error::invalid(
                "The snap distance can be at most 200 pixels.",
            ));
        }
        if self.hotkeys.len() > 500 {
            return Err(Error::invalid("There can be at most 500 hotkeys."));
        }
        if let Some(dir) = &self.ffmpeg_dir
            && !std::path::Path::new(dir).is_absolute()
        {
            return Err(Error::invalid("Choose a complete folder path for FFmpeg."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_private() {
        let s = AppSettings::default();
        s.validate().unwrap();
        // Nothing is monitored or captured without a decision by the user.
        assert!(s.monitor_device_id.is_none() && !s.setup_finished);
    }

    #[test]
    fn disk_limits_must_make_sense() {
        let bad = AppSettings {
            disk_stop_mb: 10,
            ..Default::default()
        };
        assert!(bad.validate().is_err());
        let bad = AppSettings {
            disk_warning_mb: 200,
            disk_stop_mb: 300,
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn hotkey_actions_have_a_stable_format() {
        let action = HotkeyAction::SwitchScene {
            scene: SceneId::from("abc"),
        };
        let json = serde_json::to_value(&action).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "switch_scene", "scene": "abc"})
        );
    }
}
