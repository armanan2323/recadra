//! Sources and their settings.

use rift_core::{Error, FrameRate, Result, Rgba, Size, SourceId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::filter::Filter;

/// Number of independent audio tracks in the mixer.
pub const AUDIO_TRACKS: u8 = 6;

/// Something that produces a picture, sound, or both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    #[serde(flatten)]
    pub kind: SourceKind,
    #[serde(default)]
    pub audio: AudioSettings,
    #[serde(default)]
    pub filters: Vec<Filter>,
}

/// The type of a source together with its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "settings", rename_all = "snake_case")]
#[ts(export)]
pub enum SourceKind {
    Display(DisplaySettings),
    Window(WindowSettings),
    Game(GameSettings),
    Camera(CameraSettings),
    Image(ImageSettings),
    Media(MediaSettings),
    Text(TextSettings),
    Color(ColorSettings),
    Browser(BrowserSettings),
    AudioInput(AudioDeviceSettings),
    AudioOutput(AudioDeviceSettings),
}

/// Source types without settings, for menus and comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SourceTypeId {
    Display,
    Window,
    Game,
    Camera,
    Image,
    Media,
    Text,
    Color,
    Browser,
    AudioInput,
    AudioOutput,
}

impl SourceTypeId {
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Display => "Display",
            Self::Window => "Window",
            Self::Game => "Game",
            Self::Camera => "Camera",
            Self::Image => "Image",
            Self::Media => "Media file",
            Self::Text => "Text",
            Self::Color => "Color",
            Self::Browser => "Browser",
            Self::AudioInput => "Microphone",
            Self::AudioOutput => "Desktop audio",
        }
    }

    pub const fn has_video(self) -> bool {
        !matches!(self, Self::AudioInput | Self::AudioOutput)
    }

    pub const fn has_audio(self) -> bool {
        matches!(self, Self::AudioInput | Self::AudioOutput | Self::Media)
    }
}

impl SourceKind {
    pub fn type_id(&self) -> SourceTypeId {
        match self {
            Self::Display(_) => SourceTypeId::Display,
            Self::Window(_) => SourceTypeId::Window,
            Self::Game(_) => SourceTypeId::Game,
            Self::Camera(_) => SourceTypeId::Camera,
            Self::Image(_) => SourceTypeId::Image,
            Self::Media(_) => SourceTypeId::Media,
            Self::Text(_) => SourceTypeId::Text,
            Self::Color(_) => SourceTypeId::Color,
            Self::Browser(_) => SourceTypeId::Browser,
            Self::AudioInput(_) => SourceTypeId::AudioInput,
            Self::AudioOutput(_) => SourceTypeId::AudioOutput,
        }
    }

    pub fn has_video(&self) -> bool {
        self.type_id().has_video()
    }

    pub fn has_audio(&self) -> bool {
        self.type_id().has_audio()
    }

    /// Default settings for a new source of the given type.
    pub fn default_for(type_id: SourceTypeId) -> Self {
        match type_id {
            SourceTypeId::Display => Self::Display(Default::default()),
            SourceTypeId::Window => Self::Window(Default::default()),
            SourceTypeId::Game => Self::Game(Default::default()),
            SourceTypeId::Camera => Self::Camera(Default::default()),
            SourceTypeId::Image => Self::Image(Default::default()),
            SourceTypeId::Media => Self::Media(Default::default()),
            SourceTypeId::Text => Self::Text(Default::default()),
            SourceTypeId::Color => Self::Color(Default::default()),
            SourceTypeId::Browser => Self::Browser(Default::default()),
            SourceTypeId::AudioInput => Self::AudioInput(Default::default()),
            SourceTypeId::AudioOutput => Self::AudioOutput(Default::default()),
        }
    }

    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Text(t) => t.validate(),
            Self::Color(c) => check_canvas_size(c.size, "The color source"),
            Self::Browser(b) => b.validate(),
            Self::Camera(c) => match &c.format {
                Some(f) => {
                    check_canvas_size(f.size, "The camera format")?;
                    f.fps.validate()
                }
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

/// Largest texture every Direct3D 11 device supports.
const MAX_TEXTURE: u32 = 16384;

fn check_canvas_size(size: Size, what: &str) -> Result<()> {
    if size.is_empty() || size.width > MAX_TEXTURE || size.height > MAX_TEXTURE {
        return Err(Error::invalid(format!(
            "{what} must be between 1 and {MAX_TEXTURE} pixels in each direction."
        )));
    }
    Ok(())
}

/// How a display is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CaptureMethod {
    /// Windows Graphics Capture, falling back to Desktop Duplication.
    #[default]
    Auto,
    GraphicsCapture,
    DesktopDuplication,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct DisplaySettings {
    /// Device path of the monitor. Survives restarts and port changes.
    pub display_id: String,
    /// Name at the time of selection, shown while the monitor is disconnected.
    pub display_name: String,
    pub capture_cursor: bool,
    pub method: CaptureMethod,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            display_id: String::new(),
            display_name: String::new(),
            capture_cursor: true,
            method: CaptureMethod::Auto,
        }
    }
}

/// Describes a window so that it can be found again after a restart.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WindowTarget {
    pub title: String,
    pub class: String,
    /// File name of the program, such as "notepad.exe".
    pub exe: String,
}

/// What has to match when looking for the window again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum WindowMatch {
    /// Same program. Prefers the same title.
    #[default]
    Program,
    /// Same program and exactly the same title.
    Title,
    /// Same program and window type. Prefers the same title.
    WindowType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct WindowSettings {
    pub target: Option<WindowTarget>,
    pub matching: WindowMatch,
    pub capture_cursor: bool,
    /// Leave out the title bar and window borders.
    pub client_area_only: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            target: None,
            matching: WindowMatch::Program,
            capture_cursor: true,
            client_area_only: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GameCaptureMode {
    /// Whatever program currently fills a whole monitor.
    #[default]
    AnyFullscreen,
    SpecificWindow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct GameSettings {
    pub mode: GameCaptureMode,
    pub target: Option<WindowTarget>,
    pub capture_cursor: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            mode: GameCaptureMode::AnyFullscreen,
            target: None,
            capture_cursor: true,
        }
    }
}

/// A resolution and frame rate offered by a camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CameraFormat {
    pub size: Size,
    pub fps: FrameRate,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct CameraSettings {
    pub device_id: String,
    pub device_name: String,
    /// `None` lets Rift Studio choose a suitable format.
    pub format: Option<CameraFormat>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ImageSettings {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct MediaSettings {
    pub path: String,
    pub looping: bool,
    /// Start from the beginning each time the source appears.
    pub restart_when_shown: bool,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            path: String::new(),
            looping: true,
            restart_when_shown: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TextVerticalAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct FontStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct TextSettings {
    pub text: String,
    pub font: String,
    /// Height of the font in canvas pixels.
    pub size: f32,
    pub style: FontStyle,
    pub color: Rgba,
    /// Fill behind the text. `None` keeps it transparent.
    pub background: Option<Rgba>,
    pub outline_width: f32,
    pub outline_color: Rgba,
    pub align: TextAlign,
    pub vertical_align: TextVerticalAlign,
    /// Fixed area in pixels. Text wraps at its width. `None` follows the text.
    pub area: Option<Size>,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            text: "Text".into(),
            font: "Segoe UI".into(),
            size: 72.0,
            style: FontStyle::default(),
            color: Rgba::WHITE,
            background: None,
            outline_width: 0.0,
            outline_color: Rgba::BLACK,
            align: TextAlign::Left,
            vertical_align: TextVerticalAlign::Top,
            area: None,
        }
    }
}

impl TextSettings {
    fn validate(&self) -> Result<()> {
        if !self.size.is_finite() || !(4.0..=2000.0).contains(&self.size) {
            return Err(Error::invalid("The font size must be between 4 and 2000."));
        }
        if !self.outline_width.is_finite() || !(0.0..=100.0).contains(&self.outline_width) {
            return Err(Error::invalid(
                "The outline must be between 0 and 100 pixels wide.",
            ));
        }
        if self.text.chars().count() > 20_000 {
            return Err(Error::invalid("The text is limited to 20,000 characters."));
        }
        match self.area {
            Some(area) => check_canvas_size(area, "The text area"),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ColorSettings {
    pub color: Rgba,
    pub size: Size,
}

impl Default for ColorSettings {
    fn default() -> Self {
        Self {
            color: Rgba::rgb(0x2F, 0x6F, 0x82),
            size: Size::new(1920, 1080),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct BrowserSettings {
    pub url: String,
    pub size: Size,
    /// Extra styles applied to the page, for example to hide its background and scroll bars.
    pub css: String,
    /// Closes the page while it is hidden. Otherwise it stays open and goes on.
    pub reload_when_shown: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            url: String::new(),
            size: Size::new(1280, 720),
            // The same as in OBS Studio, because most overlays are made for it.
            css: "body { background-color: transparent; margin: 0 auto; overflow: hidden; }".into(),
            reload_when_shown: false,
        }
    }
}

impl BrowserSettings {
    fn validate(&self) -> Result<()> {
        check_canvas_size(self.size, "The browser page")?;
        let url = self.url.trim();
        // Only web pages. Local files would let a page read the disk through
        // relative links, and script URLs would run in an unexpected context.
        if !url.is_empty() && !url.starts_with("https://") && !url.starts_with("http://") {
            return Err(Error::invalid(
                "The address must start with https:// or http://.",
            ));
        }
        Ok(())
    }
}

/// Settings shared by microphone and desktop audio sources.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AudioDeviceSettings {
    /// Endpoint id, or `None` to follow the Windows default device.
    pub device_id: Option<String>,
    pub device_name: String,
}

/// Whether a source is played back locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MonitorMode {
    #[default]
    Off,
    /// Heard locally, but not recorded or streamed.
    MonitorOnly,
    MonitorAndOutput,
}

/// Mixer settings of a source.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AudioSettings {
    /// Fader position in decibels. -100 and below is silent.
    pub volume_db: f32,
    pub muted: bool,
    /// -1 is left only, 1 is right only.
    pub balance: f32,
    pub mono: bool,
    /// Positive values play the sound later.
    pub sync_offset_ms: i32,
    pub monitor: MonitorMode,
    /// Bit n set means the source is part of track n + 1.
    pub tracks: u8,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            volume_db: 0.0,
            muted: false,
            balance: 0.0,
            mono: false,
            sync_offset_ms: 0,
            monitor: MonitorMode::Off,
            tracks: (1 << AUDIO_TRACKS) - 1,
        }
    }
}

impl AudioSettings {
    pub const MIN_DB: f32 = -100.0;
    pub const MAX_DB: f32 = 20.0;
    pub const MIN_OFFSET_MS: i32 = -500;
    pub const MAX_OFFSET_MS: i32 = 2000;

    pub fn validate(&self) -> Result<()> {
        if !self.volume_db.is_finite() || !(Self::MIN_DB..=Self::MAX_DB).contains(&self.volume_db) {
            return Err(Error::invalid(
                "The volume must be between -100 and +20 dB.",
            ));
        }
        if !self.balance.is_finite() || !(-1.0..=1.0).contains(&self.balance) {
            return Err(Error::invalid("The balance must be between -1 and 1."));
        }
        if !(Self::MIN_OFFSET_MS..=Self::MAX_OFFSET_MS).contains(&self.sync_offset_ms) {
            return Err(Error::invalid(format!(
                "The sync offset must be between {} and {} ms.",
                Self::MIN_OFFSET_MS,
                Self::MAX_OFFSET_MS
            )));
        }
        if self.tracks >> AUDIO_TRACKS != 0 {
            return Err(Error::invalid("There are only six audio tracks."));
        }
        Ok(())
    }

    /// Linear gain of the fader, zero when muted or at the bottom.
    pub fn gain(&self) -> f32 {
        if self.muted || self.volume_db <= Self::MIN_DB {
            0.0
        } else {
            10f32.powf(self.volume_db / 20.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_serialize_with_a_readable_type_tag() {
        let source = Source {
            id: SourceId::from("s1"),
            name: "Backdrop".into(),
            kind: SourceKind::Color(ColorSettings {
                color: Rgba::rgb(1, 2, 3),
                size: Size::new(10, 20),
            }),
            audio: AudioSettings::default(),
            filters: vec![],
        };
        let json = serde_json::to_value(&source).unwrap();
        assert_eq!(json["type"], "color");
        assert_eq!(json["settings"]["color"], "#010203");
        assert_eq!(serde_json::from_value::<Source>(json).unwrap(), source);
    }

    #[test]
    fn missing_settings_fall_back_to_defaults() {
        // Files written by older versions may lack newer fields.
        let json = r#"{"id":"a","name":"T","type":"text","settings":{"text":"Hi"}}"#;
        let source: Source = serde_json::from_str(json).unwrap();
        let SourceKind::Text(text) = &source.kind else {
            panic!("wrong type")
        };
        assert_eq!(text.text, "Hi");
        assert_eq!(text.font, "Segoe UI");
        assert_eq!(source.audio, AudioSettings::default());
    }

    #[test]
    fn browser_sources_only_accept_web_addresses() {
        let page = |url: &str| {
            SourceKind::Browser(BrowserSettings {
                url: url.into(),
                ..Default::default()
            })
        };
        assert!(page("https://example.com").validate().is_ok());
        assert!(page("").validate().is_ok());
        assert!(page("file:///C:/Windows/win.ini").validate().is_err());
        assert!(page("javascript:alert(1)").validate().is_err());
    }

    #[test]
    fn gain_follows_the_fader() {
        let at = |volume_db| {
            AudioSettings {
                volume_db,
                ..Default::default()
            }
            .gain()
        };
        assert_eq!(at(0.0), 1.0);
        assert!((at(-6.0) - 0.501).abs() < 0.001);
        assert_eq!(at(-100.0), 0.0);
        assert_eq!(
            AudioSettings {
                muted: true,
                ..Default::default()
            }
            .gain(),
            0.0
        );
    }

    #[test]
    fn invalid_mixer_values_are_rejected() {
        let bad = [
            AudioSettings {
                volume_db: f32::NAN,
                ..Default::default()
            },
            AudioSettings {
                volume_db: 30.0,
                ..Default::default()
            },
            AudioSettings {
                balance: 2.0,
                ..Default::default()
            },
            AudioSettings {
                sync_offset_ms: -9000,
                ..Default::default()
            },
            AudioSettings {
                tracks: 0b1000_0000,
                ..Default::default()
            },
        ];
        assert!(bad.iter().all(|a| a.validate().is_err()));
        assert!(AudioSettings::default().validate().is_ok());
    }
}
