//! The video encoders that Recadra can use.

use recadra_ffmpeg::PixelFormat;
use recadra_project::profile::VideoCodec;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EncoderFamily {
    /// NVIDIA graphics cards.
    Nvenc,
    /// Intel Quick Sync Video.
    Qsv,
    /// AMD graphics cards.
    Amf,
    /// The software encoder that is part of Windows.
    MediaFoundation,
    OpenH264,
    SvtAv1,
    /// Only in FFmpeg builds that the user installed.
    X264,
    X265,
}

impl EncoderFamily {
    pub const fn is_hardware(self) -> bool {
        matches!(self, Self::Nvenc | Self::Qsv | Self::Amf)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EncoderInfo {
    /// Name in FFmpeg and in profiles.
    pub id: &'static str,
    pub name: &'static str,
    pub codec: VideoCodec,
    pub family: EncoderFamily,
}

impl EncoderInfo {
    /// False when the encoder always works the same way, whatever preset is chosen.
    pub const fn has_presets(&self) -> bool {
        !matches!(
            self.family,
            EncoderFamily::OpenH264 | EncoderFamily::MediaFoundation
        )
    }

    /// Layout of the pictures in system memory that the encoder accepts.
    pub const fn pixel_format(&self) -> PixelFormat {
        match self.family {
            EncoderFamily::OpenH264
            | EncoderFamily::SvtAv1
            | EncoderFamily::X264
            | EncoderFamily::X265 => PixelFormat::Yuv420p,
            _ => PixelFormat::Nv12,
        }
    }
}

const fn info(
    id: &'static str,
    name: &'static str,
    codec: VideoCodec,
    family: EncoderFamily,
) -> EncoderInfo {
    EncoderInfo {
        id,
        name,
        codec,
        family,
    }
}

/// In order of preference for each codec: hardware first, then the best software.
pub static ENCODERS: &[EncoderInfo] = &[
    info(
        "h264_nvenc",
        "NVIDIA NVENC H.264",
        VideoCodec::H264,
        EncoderFamily::Nvenc,
    ),
    info(
        "h264_qsv",
        "Intel Quick Sync H.264",
        VideoCodec::H264,
        EncoderFamily::Qsv,
    ),
    info(
        "h264_amf",
        "AMD AMF H.264",
        VideoCodec::H264,
        EncoderFamily::Amf,
    ),
    info(
        "libx264",
        "x264 (software)",
        VideoCodec::H264,
        EncoderFamily::X264,
    ),
    info(
        "libopenh264",
        "OpenH264 (software)",
        VideoCodec::H264,
        EncoderFamily::OpenH264,
    ),
    info(
        "h264_mf",
        "Windows H.264 (software)",
        VideoCodec::H264,
        EncoderFamily::MediaFoundation,
    ),
    info(
        "hevc_nvenc",
        "NVIDIA NVENC HEVC",
        VideoCodec::Hevc,
        EncoderFamily::Nvenc,
    ),
    info(
        "hevc_qsv",
        "Intel Quick Sync HEVC",
        VideoCodec::Hevc,
        EncoderFamily::Qsv,
    ),
    info(
        "hevc_amf",
        "AMD AMF HEVC",
        VideoCodec::Hevc,
        EncoderFamily::Amf,
    ),
    info(
        "libx265",
        "x265 (software)",
        VideoCodec::Hevc,
        EncoderFamily::X265,
    ),
    info(
        "av1_nvenc",
        "NVIDIA NVENC AV1",
        VideoCodec::Av1,
        EncoderFamily::Nvenc,
    ),
    info(
        "av1_qsv",
        "Intel Quick Sync AV1",
        VideoCodec::Av1,
        EncoderFamily::Qsv,
    ),
    info(
        "av1_amf",
        "AMD AMF AV1",
        VideoCodec::Av1,
        EncoderFamily::Amf,
    ),
    info(
        "libsvtav1",
        "SVT-AV1 (software)",
        VideoCodec::Av1,
        EncoderFamily::SvtAv1,
    ),
];

pub fn find_encoder(id: &str) -> Option<&'static EncoderInfo> {
    ENCODERS.iter().find(|e| e.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_codec_has_a_software_fallback_or_is_optional() {
        for codec in [VideoCodec::H264, VideoCodec::Av1] {
            assert!(
                ENCODERS
                    .iter()
                    .any(|e| e.codec == codec && !e.family.is_hardware()),
                "{codec:?}"
            );
        }
        let mut ids: Vec<_> = ENCODERS.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ENCODERS.len());
    }
}
