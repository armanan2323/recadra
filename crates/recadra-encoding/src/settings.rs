//! Translates the settings of a profile into options of each encoder.

use recadra_core::{FrameRate, Size};
use recadra_ffmpeg::{ColorInfo, VideoEncoderParams};
use recadra_project::profile::{EncoderPreset, RateControl, VideoCodec, VideoEncoderSettings};

use crate::catalog::{EncoderFamily, EncoderInfo};

/// Properties of the pictures that go into an encoder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputFormat {
    pub size: Size,
    pub fps: FrameRate,
    pub color: ColorInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Recording,
    Streaming,
}

/// Converts a quality level on the scale of H.264 to that of AV1 encoders, which goes
/// up to 63 and reaches similar quality at higher numbers.
fn av1_level(level: u8) -> u8 {
    ((level as u32 * 57 + 25) / 51 + 6).min(63) as u8
}

/// Highest bit rate in quality mode: half a bit per pixel at 60 FPS, for example 62 Mbit/s
/// for 1080p. More than that is only reached by noise.
fn quality_limit(format: OutputFormat) -> u64 {
    let pixels = format.size.width as f64 * format.size.height as f64;
    (pixels * format.fps.as_f64().max(60.0) * 0.5).max(10e6) as u64
}

/// Options for opening `encoder`. With `safe`, features that older hardware lacks are
/// left out.
pub fn video_params(
    encoder: &EncoderInfo,
    settings: &VideoEncoderSettings,
    format: OutputFormat,
    purpose: Purpose,
    safe: bool,
) -> VideoEncoderParams {
    use EncoderPreset::{Balanced, Performance, Quality};
    let preset = settings.preset;
    let pick = |fast: &str, medium: &str, good: &str| {
        match preset {
            Performance => fast,
            Balanced => medium,
            Quality => good,
        }
        .to_owned()
    };
    let gop = (settings.keyframe_interval_s as f64 * format.fps.as_f64()).round() as u32;
    let mut options: Vec<(String, String)> = Vec::new();
    let mut set = |key: &str, value: &dyn std::fmt::Display| {
        options.push((key.to_owned(), value.to_string()));
    };
    let mut p = VideoEncoderParams {
        codec: encoder.id.to_owned(),
        size: format.size,
        fps: format.fps,
        pixel_format: encoder.pixel_format(),
        color: format.color,
        // Without a value FFmpeg would aim at a low default bit rate.
        bit_rate: Some(0),
        max_rate: None,
        buffer_size: None,
        gop: gop.max(1),
        b_frames: Some(0),
        global_quality: None,
        options: Vec::new(),
        global_header: true,
    };
    let level = match settings.rate_control {
        RateControl::Cbr { kbps } => {
            let rate = kbps as u64 * 1000;
            (p.bit_rate, p.max_rate, p.buffer_size) = (Some(rate), Some(rate), Some(rate));
            None
        }
        RateControl::Vbr { kbps, max_kbps } => {
            let max = max_kbps as u64 * 1000;
            p.bit_rate = Some(kbps as u64 * 1000);
            (p.max_rate, p.buffer_size) = (Some(max), Some(max * 2));
            None
        }
        RateControl::Quality { level } if encoder.codec == VideoCodec::Av1 => {
            Some(av1_level(level))
        }
        RateControl::Quality { level } => Some(level),
    };
    let constant = matches!(settings.rate_control, RateControl::Cbr { .. });
    let b_frames = if safe { 0 } else { 2 };

    match encoder.family {
        EncoderFamily::Nvenc => {
            set("preset", &pick("p2", "p5", "p7"));
            set("tune", &"hq");
            set("rc", &if constant { "cbr" } else { "vbr" });
            if let Some(level) = level {
                set("cq", &level);
                // The driver would apply a low limit of its own.
                p.max_rate = Some(quality_limit(format));
            }
            // Requested keyframes must be usable as a starting point.
            set("forced-idr", &1);
            if !safe {
                set("spatial-aq", &1);
                set("multipass", &pick("disabled", "qres", "fullres"));
                if preset != Performance {
                    p.b_frames = Some(b_frames);
                    set("b_ref_mode", &"middle");
                }
            }
        }
        EncoderFamily::Qsv => {
            set("preset", &pick("veryfast", "medium", "veryslow"));
            set("forced_idr", &1);
            if preset != Performance {
                p.b_frames = Some(b_frames);
            }
            if let Some(level) = level {
                // Without a bit rate this selects "intelligent constant quality".
                set("global_quality", &level.max(1));
            }
        }
        EncoderFamily::Amf => {
            set("usage", &"transcoding");
            set("quality", &pick("speed", "balanced", "quality"));
            set("forced_idr", &1);
            match (settings.rate_control, level) {
                (RateControl::Cbr { .. }, _) => set("rc", &"cbr"),
                (RateControl::Vbr { .. }, _) => set("rc", &"vbr_peak"),
                (_, level) => {
                    let level = level.unwrap_or(23) as u32;
                    // AV1 counts to 255 here.
                    let qp = if encoder.codec == VideoCodec::Av1 {
                        level * 4
                    } else {
                        level
                    };
                    set("rc", &"cqp");
                    set("qp_i", &qp);
                    set("qp_p", &(qp + 2));
                }
            }
        }
        EncoderFamily::MediaFoundation => {
            set("hw_encoding", &0);
            set(
                "scenario",
                &if purpose == Purpose::Streaming {
                    "live_streaming"
                } else {
                    "archive"
                },
            );
            match (settings.rate_control, level) {
                (RateControl::Cbr { .. }, _) => set("rate_control", &"cbr"),
                (RateControl::Vbr { .. }, _) => set("rate_control", &"pc_vbr"),
                (_, level) => {
                    set("rate_control", &"quality");
                    set(
                        "quality",
                        &(100 - level.unwrap_or(23) as i32 * 14 / 10).clamp(5, 100),
                    );
                }
            }
        }
        EncoderFamily::OpenH264 => {
            set("profile", &"high");
            set("allow_skip_frames", &0);
            if let Some(level) = level {
                // The encoder has no constant quality mode. A narrow range of
                // quantisers has the same effect.
                set("rc_mode", &"quality");
                set("qmin", &level);
                set("qmax", &(level + 2).min(51));
                // The highest rate that the encoder accepts for every resolution.
                p.bit_rate = Some(200_000_000);
            } else {
                set("rc_mode", &"bitrate");
            }
        }
        EncoderFamily::SvtAv1 => {
            set("preset", &pick("11", "10", "8"));
            // Only the real-time mode is fast enough. It has no variable bit rate, so the
            // average is used as a constant rate. A separate maximum is not allowed.
            p.max_rate = None;
            if let Some(level) = level {
                set("crf", &level);
                set("svtav1-params", &"rtc=1:pred-struct=1");
            } else {
                set("svtav1-params", &"rtc=1:pred-struct=1:rc=2");
            }
        }
        EncoderFamily::X264 | EncoderFamily::X265 => {
            set("preset", &pick("superfast", "veryfast", "medium"));
            p.b_frames = Some(b_frames);
            if let Some(level) = level {
                set("crf", &level);
            }
            if constant && encoder.family == EncoderFamily::X264 {
                set("nal-hrd", &"cbr");
            }
        }
    }
    p.options = options;
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ENCODERS;

    #[test]
    fn all_combinations_produce_consistent_options() {
        let format = OutputFormat {
            size: Size::new(1280, 720),
            fps: FrameRate::new(60_000, 1001),
            color: ColorInfo::default(),
        };
        let rates = [
            RateControl::Cbr { kbps: 6000 },
            RateControl::Vbr {
                kbps: 6000,
                max_kbps: 9000,
            },
            RateControl::Quality { level: 23 },
        ];
        for encoder in ENCODERS {
            for rate_control in rates {
                for safe in [false, true] {
                    let settings = VideoEncoderSettings {
                        rate_control,
                        keyframe_interval_s: 2,
                        ..Default::default()
                    };
                    let p = video_params(encoder, &settings, format, Purpose::Streaming, safe);
                    assert_eq!(p.gop, 120);
                    let mut keys: Vec<_> = p.options.iter().map(|(k, _)| k).collect();
                    keys.sort();
                    keys.dedup();
                    assert_eq!(
                        keys.len(),
                        p.options.len(),
                        "{}: duplicate options",
                        encoder.id
                    );
                    if let RateControl::Cbr { .. } = rate_control {
                        assert_eq!(p.bit_rate, Some(6_000_000));
                    }
                    if safe {
                        assert_eq!(p.b_frames, Some(0));
                    }
                }
            }
        }
    }

    #[test]
    fn av1_levels_cover_the_scale() {
        assert_eq!((av1_level(0), av1_level(23), av1_level(51)), (6, 32, 63));
    }
}
