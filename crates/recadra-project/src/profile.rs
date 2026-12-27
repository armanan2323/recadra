//! Output profiles: video, audio, recording and streaming settings.

use recadra_core::{Error, FrameRate, ProfileId, Result, Size, said};
use recadra_scenes::ScaleFilter;
use recadra_scenes::source::AUDIO_TRACKS;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::filename::FilenameTemplate;

const MAX_DIMENSION: u32 = 7680;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    #[serde(default)]
    pub video: VideoSettings,
    #[serde(default)]
    pub audio: AudioMixSettings,
    #[serde(default)]
    pub recording: RecordingSettings,
    #[serde(default)]
    pub streaming: StreamSettings,
}

impl Profile {
    pub fn new(name: &str) -> Self {
        Self {
            id: ProfileId::new(),
            name: name.to_owned(),
            video: VideoSettings::default(),
            audio: AudioMixSettings::default(),
            recording: RecordingSettings::default(),
            streaming: StreamSettings::default(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() || self.name.chars().count() > 120 {
            return Err(Error::invalid(
                "Enter a profile name of up to 120 characters.",
            ));
        }
        self.video.validate()?;
        self.audio.validate()?;
        self.recording.validate()?;
        self.streaming.validate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ColorSpaceSetting {
    #[default]
    Bt709,
    Bt601,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ColorRangeSetting {
    /// 16 to 235, expected by most players and services.
    #[default]
    Limited,
    /// 0 to 255.
    Full,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VideoSettings {
    /// Size of the canvas that scenes are arranged on.
    pub base: Size,
    /// Size of recordings and streams unless they override it.
    pub output: Size,
    pub fps: FrameRate,
    pub downscale_filter: ScaleFilter,
    pub color_space: ColorSpaceSetting,
    pub color_range: ColorRangeSetting,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            base: Size::new(1920, 1080),
            output: Size::new(1920, 1080),
            fps: FrameRate::whole(60),
            downscale_filter: ScaleFilter::Bicubic,
            color_space: ColorSpaceSetting::Bt709,
            color_range: ColorRangeSetting::Limited,
        }
    }
}

fn check_size(size: Size, what: &str) -> Result<()> {
    if size.width < 32
        || size.height < 32
        || size.width > MAX_DIMENSION
        || size.height > MAX_DIMENSION
    {
        return Err(Error::invalid(format!(
            "{what} must be between 32 and {MAX_DIMENSION} pixels in each direction."
        )));
    }
    if !size.width.is_multiple_of(2) || !size.height.is_multiple_of(2) {
        return Err(Error::invalid(format!("{what} must use even numbers.")));
    }
    Ok(())
}

impl VideoSettings {
    pub fn validate(&self) -> Result<()> {
        check_size(self.base, "The canvas size")?;
        check_size(self.output, "The output size")?;
        self.fps.validate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ChannelLayout {
    Mono,
    #[default]
    Stereo,
    Surround51,
    Surround71,
}

impl ChannelLayout {
    pub const fn channels(self) -> u32 {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
            Self::Surround51 => 6,
            Self::Surround71 => 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AudioMixSettings {
    pub sample_rate: u32,
    pub channels: ChannelLayout,
    /// Labels written into recordings, one per track.
    pub track_names: Vec<String>,
}

impl Default for AudioMixSettings {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: ChannelLayout::Stereo,
            track_names: (1..=AUDIO_TRACKS)
                .map(|n| said(&format!("Track {n}")))
                .collect(),
        }
    }
}

impl AudioMixSettings {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.sample_rate, 44_100 | 48_000) {
            return Err(Error::invalid("The sample rate must be 44.1 or 48 kHz."));
        }
        if self.track_names.len() != AUDIO_TRACKS as usize
            || self.track_names.iter().any(|n| n.chars().count() > 60)
        {
            return Err(Error::invalid(
                "Each of the six tracks needs a name of up to 60 characters.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl VideoCodec {
    pub const fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }
}

/// Trade-off between speed and quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EncoderPreset {
    Performance,
    #[default]
    Balanced,
    Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "mode", rename_all = "snake_case")]
#[ts(export)]
pub enum RateControl {
    /// Constant bit rate, required by most streaming services.
    Cbr { kbps: u32 },
    /// Average bit rate with a peak limit.
    Vbr { kbps: u32, max_kbps: u32 },
    /// Constant quality. Lower levels look better and need more space. The scale
    /// is that of H.264 quantisers, 0 to 51.
    Quality { level: u8 },
}

impl RateControl {
    pub fn validate(self) -> Result<()> {
        let check = |kbps: u32, what: &str| {
            if (100..=500_000).contains(&kbps) {
                Ok(())
            } else {
                Err(Error::invalid(format!(
                    "{what} must be between 100 and 500,000 kbps."
                )))
            }
        };
        match self {
            Self::Cbr { kbps } => check(kbps, "The bit rate"),
            Self::Vbr { kbps, max_kbps } => {
                check(kbps, "The bit rate")?;
                check(max_kbps, "The maximum bit rate")?;
                if max_kbps < kbps {
                    return Err(Error::invalid(
                        "The maximum bit rate must not be below the average bit rate.",
                    ));
                }
                Ok(())
            }
            Self::Quality { level } if level > 51 => Err(Error::invalid(
                "The quality level must be between 0 and 51.",
            )),
            Self::Quality { .. } => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VideoEncoderSettings {
    pub codec: VideoCodec,
    /// Encoder id such as `h264_nvenc`. `None` picks the best one that passed its
    /// test on this computer.
    pub encoder: Option<String>,
    pub preset: EncoderPreset,
    pub rate_control: RateControl,
    pub keyframe_interval_s: u32,
}

impl Default for VideoEncoderSettings {
    fn default() -> Self {
        Self {
            codec: VideoCodec::H264,
            encoder: None,
            preset: EncoderPreset::Balanced,
            rate_control: RateControl::Quality { level: 22 },
            keyframe_interval_s: 2,
        }
    }
}

impl VideoEncoderSettings {
    pub fn validate(&self) -> Result<()> {
        if !(1..=20).contains(&self.keyframe_interval_s) {
            return Err(Error::invalid(
                "The keyframe interval must be between 1 and 20 seconds.",
            ));
        }
        self.rate_control.validate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Container {
    /// Stays playable when a recording is interrupted at any point.
    #[default]
    Mkv,
    Mp4,
    Mov,
}

impl Container {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mkv => "mkv",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
        }
    }

    /// Types of video that this kind of file can contain.
    pub const fn video_codecs(self) -> &'static [VideoCodec] {
        match self {
            Self::Mkv | Self::Mp4 => &[VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1],
            Self::Mov => &[VideoCodec::H264, VideoCodec::Hevc],
        }
    }

    /// Types of sound that this kind of file can contain.
    pub const fn audio_codecs(self) -> &'static [AudioCodec] {
        match self {
            Self::Mkv => &[
                AudioCodec::Aac,
                AudioCodec::Opus,
                AudioCodec::Flac,
                AudioCodec::Pcm,
            ],
            Self::Mp4 => &[AudioCodec::Aac, AudioCodec::Opus, AudioCodec::Flac],
            Self::Mov => &[AudioCodec::Aac, AudioCodec::Pcm],
        }
    }

    /// Name of the FFmpeg muxer.
    pub const fn muxer(self) -> &'static str {
        match self {
            Self::Mkv => "matroska",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AudioCodec {
    #[default]
    Aac,
    Opus,
    Flac,
    Pcm,
}

impl AudioCodec {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Aac => "AAC",
            Self::Opus => "Opus",
            Self::Flac => "FLAC",
            Self::Pcm => "uncompressed",
        }
    }

    /// Name of the FFmpeg encoder.
    pub const fn encoder(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Opus => "libopus",
            Self::Flac => "flac",
            Self::Pcm => "pcm_s16le",
        }
    }

    pub const fn has_bitrate(self) -> bool {
        matches!(self, Self::Aac | Self::Opus)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct RecordingSettings {
    /// Target folder. Empty means the Videos folder.
    pub directory: String,
    pub filename: String,
    pub container: Container,
    pub video: VideoEncoderSettings,
    /// Overrides the output size of the profile.
    pub size: Option<Size>,
    pub audio_codec: AudioCodec,
    pub audio_kbps: u32,
    /// Bit n set means track n + 1 is recorded.
    pub tracks: u8,
    /// After recording to MKV, also create an MP4 without re-encoding.
    pub remux_to_mp4: bool,
    /// How much a replay contains at least.
    pub replay_seconds: u32,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self {
            directory: String::new(),
            filename: FilenameTemplate::DEFAULT.into(),
            container: Container::Mkv,
            video: VideoEncoderSettings::default(),
            size: None,
            audio_codec: AudioCodec::Aac,
            audio_kbps: 192,
            tracks: 0b1,
            remux_to_mp4: false,
            replay_seconds: 30,
        }
    }
}

fn check_audio_kbps(kbps: u32) -> Result<()> {
    if (32..=512).contains(&kbps) {
        Ok(())
    } else {
        Err(Error::invalid(
            "The audio bit rate must be between 32 and 512 kbps.",
        ))
    }
}

impl RecordingSettings {
    pub fn validate(&self) -> Result<()> {
        if !self.directory.is_empty() && !std::path::Path::new(&self.directory).is_absolute() {
            return Err(Error::invalid(
                "Choose a complete folder path for recordings.",
            ));
        }
        FilenameTemplate::parse(&self.filename)?;
        self.video.validate()?;
        if let Some(size) = self.size {
            check_size(size, "The recording size")?;
        }
        check_audio_kbps(self.audio_kbps)?;
        if self.tracks == 0 || self.tracks >> AUDIO_TRACKS != 0 {
            return Err(Error::invalid("Select at least one audio track to record."));
        }
        if !(5..=300).contains(&self.replay_seconds) {
            return Err(Error::invalid(
                "A replay can contain between 5 and 300 seconds.",
            ));
        }
        if !self.container.video_codecs().contains(&self.video.codec) {
            return Err(Error::invalid(format!(
                "{} files cannot contain {} video. Choose H.264, or MKV as the file format.",
                self.container.extension().to_uppercase(),
                self.video.codec.label(),
            )));
        }
        if !self.container.audio_codecs().contains(&self.audio_codec) {
            return Err(Error::invalid(format!(
                "{} files cannot contain {} audio. Choose AAC, or MKV as the file format.",
                self.container.extension().to_uppercase(),
                self.audio_codec.label(),
            )));
        }
        Ok(())
    }

    /// Indices of the recorded tracks.
    pub fn track_indices(&self) -> impl Iterator<Item = usize> + '_ {
        (0..AUDIO_TRACKS as usize).filter(|n| self.tracks & (1 << n) != 0)
    }
}

/// How to continue after the connection is lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ReconnectSettings {
    pub enabled: bool,
    pub initial_delay_s: u32,
    pub max_delay_s: u32,
    pub max_attempts: u32,
}

impl Default for ReconnectSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_delay_s: 2,
            max_delay_s: 60,
            max_attempts: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct StreamSettings {
    /// Server address without the stream key, which is kept in the Windows
    /// Credential Manager and never written to this file.
    pub server: String,
    pub video: VideoEncoderSettings,
    pub size: Option<Size>,
    pub audio_kbps: u32,
    /// Zero-based index of the track that is streamed.
    pub audio_track: u8,
    pub reconnect: ReconnectSettings,
    pub second: SecondServer,
}

/// Another service that gets the same stream at the same time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct SecondServer {
    pub enabled: bool,
    /// Address without the stream key, like that of the first server.
    pub server: String,
}

/// Tells the servers of a profile apart. Each has a stream key of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StreamServer {
    First,
    Second,
}

impl StreamServer {
    pub const ALL: [Self; 2] = [Self::First, Self::Second];
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            server: String::new(),
            video: VideoEncoderSettings {
                rate_control: RateControl::Cbr { kbps: 6000 },
                ..Default::default()
            },
            size: None,
            audio_kbps: 160,
            audio_track: 0,
            reconnect: ReconnectSettings::default(),
            second: SecondServer::default(),
        }
    }
}

impl StreamSettings {
    /// Where the stream goes, with the addresses that were entered.
    pub fn servers(&self) -> Vec<(StreamServer, &str)> {
        let second = self
            .second
            .enabled
            .then_some((StreamServer::Second, self.second.server.trim()));
        std::iter::once((StreamServer::First, self.server.trim()))
            .chain(second)
            .collect()
    }

    pub fn validate(&self) -> Result<()> {
        self.video.validate()?;
        if let Some(size) = self.size {
            check_size(size, "The stream size")?;
        }
        check_audio_kbps(self.audio_kbps)?;
        if self.audio_track >= AUDIO_TRACKS {
            return Err(Error::invalid("There are only six audio tracks."));
        }
        let r = &self.reconnect;
        if r.initial_delay_s == 0
            || r.initial_delay_s > r.max_delay_s
            || r.max_delay_s > 600
            || !(1..=1000).contains(&r.max_attempts)
        {
            return Err(Error::invalid(
                "Check the reconnect settings: the first delay must be at least 1 second and \
                 not longer than the maximum, which can be up to 10 minutes.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        Profile::new("Main").validate().unwrap();
    }

    #[test]
    fn unusable_values_are_rejected() {
        let mut p = Profile::new("Main");
        p.video.output = Size::new(1921, 1080);
        assert!(p.validate().is_err());

        let mut p = Profile::new("Main");
        p.recording.video.rate_control = RateControl::Vbr {
            kbps: 5000,
            max_kbps: 4000,
        };
        assert!(p.validate().is_err());

        let mut p = Profile::new("Main");
        p.recording.directory = "relative".into();
        assert!(p.validate().is_err());

        let mut p = Profile::new("Main");
        p.recording.tracks = 0;
        assert!(p.validate().is_err());

        let mut p = Profile::new("Main");
        p.recording.filename = "{nope}".into();
        assert!(p.validate().is_err());

        for (seconds, allowed) in [(4, false), (5, true), (300, true), (301, false)] {
            let mut p = Profile::new("Main");
            p.recording.replay_seconds = seconds;
            assert_eq!(p.validate().is_ok(), allowed, "{seconds}");
        }

        let mut p = Profile::new("Main");
        p.streaming.reconnect.initial_delay_s = 100;
        assert!(p.validate().is_err());

        assert!(Profile::new("  ").validate().is_err());
    }

    #[test]
    fn a_file_format_allows_only_what_it_can_contain() {
        let mut p = Profile::new("Main");
        p.recording.container = Container::Mov;
        p.recording.video.codec = VideoCodec::Av1;
        let error = p.validate().unwrap_err();
        assert!(
            error.message.contains("MOV files cannot contain AV1 video"),
            "{error}"
        );
        p.recording.container = Container::Mp4;
        p.validate().unwrap();
        p.recording.audio_codec = AudioCodec::Pcm;
        assert!(p.validate().is_err());
    }

    #[test]
    fn older_files_without_newer_fields_load() {
        let p: Profile =
            serde_json::from_str(r#"{"id":"x","name":"Old","recording":{"container":"mp4"}}"#)
                .unwrap();
        assert_eq!(p.recording.container, Container::Mp4);
        assert_eq!(p.recording.audio_kbps, 192);
        assert_eq!(p.streaming.servers(), [(StreamServer::First, "")]);
        p.validate().unwrap();
    }

    #[test]
    fn a_second_server_is_only_used_when_it_is_switched_on() {
        let mut s = StreamSettings {
            server: " rtmps://one.example/app ".into(),
            second: SecondServer {
                enabled: false,
                server: "rtmp://two.example/app".into(),
            },
            ..Default::default()
        };
        let first = (StreamServer::First, "rtmps://one.example/app");
        assert_eq!(s.servers(), [first]);
        s.second.enabled = true;
        let second = (StreamServer::Second, "rtmp://two.example/app");
        assert_eq!(s.servers(), [first, second]);
    }

    #[test]
    fn track_mask_lists_selected_tracks() {
        let r = RecordingSettings {
            tracks: 0b100101,
            ..Default::default()
        };
        assert_eq!(r.track_indices().collect::<Vec<_>>(), [0, 2, 5]);
    }
}
