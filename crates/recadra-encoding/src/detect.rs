//! Finds out which encoders really work on this computer.
//!
//! The presence of an encoder in FFmpeg says nothing about the hardware. Each one
//! therefore encodes a short clip, which is decoded again and compared.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use recadra_core::{Error, ErrorKind, FrameRate, Result, Size};
use recadra_ffmpeg::{
    ColorInfo, Decoded, Interrupt, MediaDecoder, MediaDecoderOptions, Muxer, MuxerStream,
    PixelFormat, VideoEncoder, VideoEncoderParams, VideoFrame, encoder_exists,
};
use recadra_project::profile::{VideoCodec, VideoEncoderSettings};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::catalog::{ENCODERS, EncoderFamily, EncoderInfo};
use crate::settings::{OutputFormat, Purpose, video_params};

const SIZE: Size = Size::new(1280, 720);
const FRAMES: i64 = 60;

/// The test clip gets lighter after this number of frames.
const STEP: i64 = 20;

/// Drivers can hang. A test that takes longer has failed.
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum EncoderState {
    /// A test clip was encoded and decoded correctly.
    Available {
        /// Measured speed at 1280x720.
        fps: u32,
    },
    /// Not part of the FFmpeg version in use.
    NotIncluded,
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EncoderReport {
    pub id: String,
    pub name: String,
    pub codec: VideoCodec,
    pub family: EncoderFamily,
    pub hardware: bool,
    /// The preset in the settings has an effect.
    pub has_presets: bool,
    #[serde(flatten)]
    pub state: EncoderState,
}

impl EncoderReport {
    pub fn new(info: &EncoderInfo, state: EncoderState) -> Self {
        Self {
            id: info.id.into(),
            name: info.name.into(),
            codec: info.codec,
            family: info.family,
            hardware: info.family.is_hardware(),
            has_presets: info.has_presets(),
            state,
        }
    }

    pub fn is_available(&self) -> bool {
        matches!(self.state, EncoderState::Available { .. })
    }

    /// Estimates whether the encoder can keep up with an output in real time. The test
    /// uses a small picture, so this is only a rough guide.
    pub fn is_fast_enough(&self, size: Size, fps: FrameRate) -> bool {
        let EncoderState::Available { fps: measured } = self.state else {
            return false;
        };
        let pixels = |s: Size| s.width as f64 * s.height as f64;
        measured as f64 * pixels(SIZE) >= fps.as_f64() * pixels(size)
    }
}

fn luma(frame: i64) -> u8 {
    50 + (frame / STEP) as u8 * 60
}

fn picture(frame: i64, format: PixelFormat) -> Result<VideoFrame> {
    let mut picture = VideoFrame::new(format, SIZE)?;
    let stride = picture.stride(0);
    if let Some(plane) = picture.plane_mut(0) {
        for (y, row) in plane.chunks_mut(stride).enumerate() {
            // Some movement and detail, so that the encoder has work to do.
            let edge = (frame as usize * 16 + y) % (SIZE.width as usize - 64);
            row.fill(luma(frame));
            row[edge..edge + 64].fill(200);
        }
    }
    for n in 1..3 {
        if let Some(plane) = picture.plane_mut(n) {
            plane.fill(128);
        }
    }
    picture.set_color(ColorInfo::default());
    picture.set_pts(frame);
    Ok(picture)
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        // Created by the test itself.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes the test clip. Returns the time that the encoder needed.
fn encode_clip(info: &EncoderInfo, path: &Path, safe: bool) -> Result<Duration> {
    let format = OutputFormat {
        size: SIZE,
        fps: FrameRate::whole(30),
        color: ColorInfo::default(),
    };
    let params = video_params(
        info,
        &VideoEncoderSettings::default(),
        format,
        Purpose::Recording,
        safe,
    );
    let mut encoder = VideoEncoder::open(&params)?;
    let mut muxer = Muxer::to_file(path, "matroska")?;
    muxer.add_stream(&encoder.params()?, &MuxerStream::default())?;
    muxer.write_header(&[], &[])?;
    let pictures = (0..FRAMES)
        .map(|n| picture(n, params.pixel_format))
        .collect::<Result<Vec<_>>>()?;
    let start = Instant::now();
    for picture in &pictures {
        encoder.send(picture)?;
        while let Some(packet) = encoder.receive()? {
            muxer.write(packet, 0)?;
        }
    }
    encoder.finish()?;
    while let Some(packet) = encoder.receive()? {
        muxer.write(packet, 0)?;
    }
    let time = start.elapsed();
    muxer.finish()?;
    Ok(time)
}

fn check_clip(path: &Path) -> Result<()> {
    let wrong = |detail: String| {
        Error::new(ErrorKind::Encoder, "The encoder produced a damaged video.").with_detail(detail)
    };
    let options = MediaDecoderOptions {
        audio_rate: 48_000,
        audio_channels: 2,
    };
    let mut decoder = MediaDecoder::open(path, options, Interrupt::new())?;
    let mut frames = 0;
    loop {
        match decoder.next()? {
            Decoded::Video { frame, .. } => {
                let row = frame.stride(0) * SIZE.height as usize / 2;
                // The moving bar covers a twentieth of the row, so the median is the
                // background.
                let mut values: Vec<u8> = frame
                    .plane(0)
                    .and_then(|p| p.get(row..row + SIZE.width as usize))
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| wrong("no pixels".into()))?;
                values.sort_unstable();
                let (got, want) = (values[values.len() / 2], luma(frames));
                if got.abs_diff(want) > 12 {
                    return Err(wrong(format!(
                        "frame {frames}: brightness {got}, not {want}"
                    )));
                }
                frames += 1;
            }
            Decoded::Audio { .. } => {}
            Decoded::End => break,
        }
    }
    if frames == FRAMES {
        Ok(())
    } else {
        Err(wrong(format!("{frames} of {FRAMES} frames")))
    }
}

/// Tests one encoder inside this process. `folder` receives a temporary file.
pub fn probe_encoder(info: &EncoderInfo, folder: &Path) -> EncoderState {
    if !encoder_exists(info.id) {
        return EncoderState::NotIncluded;
    }
    let mut problem = None;
    for safe in [false, true] {
        let name = format!("encoder-test-{}-{}.mkv", std::process::id(), info.id);
        let file = TempFile(folder.join(name));
        match encode_clip(info, &file.0, safe).and_then(|t| check_clip(&file.0).map(|()| t)) {
            Ok(time) => {
                let fps = (FRAMES as f64 / time.as_secs_f64().max(0.001)) as u32;
                return EncoderState::Available { fps };
            }
            Err(e) => {
                tracing::info!(encoder = info.id, safe, error = %e.log_line(), "test failed");
                problem.get_or_insert(e);
            }
        }
    }
    let reason = problem.map_or_else(String::new, |e| explain(info.family, &e));
    EncoderState::Failed { reason }
}

/// Tells users what a failure usually means.
fn explain(family: EncoderFamily, error: &Error) -> String {
    let hint = match family {
        EncoderFamily::Nvenc => "Needs an NVIDIA graphics card with NVENC for this codec.",
        EncoderFamily::Qsv => "Needs an Intel graphics unit with Quick Sync for this codec.",
        EncoderFamily::Amf => "Needs an AMD graphics card with AMF for this codec.",
        _ => return error.message.clone(),
    };
    hint.to_owned()
}

/// Command-line switch that makes the program test one encoder and exit.
pub const PROBE_SWITCH: &str = "--probe-encoder";

/// Prefix of the result line, which separates it from messages of drivers.
const RESULT: &str = "recadra-encoder-test:";

/// Handles [`PROBE_SWITCH`]. Returns true when the program should exit.
pub fn handle_probe_switch(mut args: impl Iterator<Item = String>, folder: &Path) -> bool {
    if args.next().as_deref() != Some(PROBE_SWITCH) {
        return false;
    }
    let state = match args.next().as_deref().and_then(crate::find_encoder) {
        Some(info) => probe_encoder(info, folder),
        None => EncoderState::NotIncluded,
    };
    println!(
        "{RESULT}{}",
        serde_json::to_string(&state).unwrap_or_default()
    );
    true
}

/// Tests one encoder in a separate process, so that a faulty driver cannot take the
/// program down. `program` must handle [`PROBE_SWITCH`].
pub fn probe_isolated(program: &Path, info: &EncoderInfo) -> EncoderState {
    let failed = |reason: &str| EncoderState::Failed {
        reason: reason.into(),
    };
    let mut command = Command::new(program);
    command
        .args([PROBE_SWITCH, info.id])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // The test must use the same libraries as this program.
    if let Ok(ffmpeg) = recadra_ffmpeg::require() {
        command.env("RECADRA_FFMPEG_DIR", &ffmpeg.info().directory);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return failed(&format!("The encoder test could not start: {e}")),
    };
    let end = Instant::now() + TIMEOUT;
    let exited = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => break false,
        }
    };
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
        return failed("The graphics driver did not respond.");
    }
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut text);
    }
    text.lines()
        .find_map(|l| l.trim().strip_prefix(RESULT))
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_else(|| failed("The graphics driver crashed during the test."))
}

#[derive(Serialize, Deserialize)]
struct Cache {
    key: String,
    results: Vec<(String, EncoderState)>,
}

/// Tests all encoders with `probe`. Results are kept in `cache` and used again while
/// `key` stays the same, which must describe the graphics drivers and FFmpeg.
pub fn detect(
    cache: Option<&Path>,
    key: &str,
    mut probe: impl FnMut(&EncoderInfo) -> EncoderState,
) -> Vec<EncoderReport> {
    let known = cache
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Cache>(&bytes).ok())
        .filter(|c| c.key == key);
    if let Some(known) = known {
        let find = |info: &EncoderInfo| known.results.iter().find(|(id, _)| id == info.id);
        let all: Option<Vec<_>> = ENCODERS
            .iter()
            .map(|info| find(info).map(|(_, state)| EncoderReport::new(info, state.clone())))
            .collect();
        if let Some(all) = all {
            return all;
        }
    }
    let reports: Vec<_> = ENCODERS
        .iter()
        .map(|info| EncoderReport::new(info, probe(info)))
        .collect();
    if let Some(path) = cache {
        let cache = Cache {
            key: key.into(),
            results: reports
                .iter()
                .map(|r| (r.id.clone(), r.state.clone()))
                .collect(),
        };
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, serde_json::to_vec(&cache).unwrap_or_default()));
        if let Err(e) = written {
            tracing::warn!(error = %e, "encoder results are not remembered");
        }
    }
    reports
}

/// Sorts encoders by preference: those of the graphics card that composes the picture, then
/// the order of [`ENCODERS`]. Returns false if they were in this order already.
///
/// Games often run on the other card of a notebook and fill it completely. An encoder on
/// that card would wait for them, however fast it is alone.
pub fn sort_by_preference(reports: &mut [EncoderReport], card: Option<EncoderFamily>) -> bool {
    let rank = |r: &EncoderReport| {
        let position = ENCODERS.iter().position(|e| e.id == r.id);
        (Some(r.family) != card, position)
    };
    if reports.is_sorted_by_key(rank) {
        return false;
    }
    reports.sort_by_key(rank);
    true
}

/// Settings to try one after the other for an output. When the choice is up to Recadra
/// , encoders that were fast enough in their test come first.
pub fn candidates(
    reports: &[EncoderReport],
    settings: &VideoEncoderSettings,
    format: OutputFormat,
    purpose: Purpose,
) -> Result<Vec<VideoEncoderParams>> {
    let mut encoders = choose(reports, settings.codec, settings.encoder.as_deref())?;
    encoders.sort_by_key(|info| {
        reports
            .iter()
            .any(|r| r.id == info.id && !r.is_fast_enough(format.size, format.fps))
    });
    Ok(encoders
        .into_iter()
        .flat_map(|info| {
            [false, true].map(|safe| video_params(info, settings, format, purpose, safe))
        })
        .collect())
}

/// Encoders to try for a codec: the chosen one, or all available ones in order of
/// preference.
pub fn choose(
    reports: &[EncoderReport],
    codec: VideoCodec,
    wanted: Option<&str>,
) -> Result<Vec<&'static EncoderInfo>> {
    if let Some(id) = wanted {
        let info = crate::find_encoder(id)
            .ok_or_else(|| Error::unsupported("The chosen encoder is unknown."))?;
        if info.codec != codec {
            return Err(Error::invalid(format!(
                "{} belongs to another video format. Choose the encoder again.",
                info.name
            )));
        }
        let report = reports.iter().find(|r| r.id == id);
        return match report.map(|r| &r.state) {
            Some(EncoderState::Failed { reason }) => Err(Error::unsupported(format!(
                "{} does not work on this computer. {reason}",
                info.name
            ))),
            Some(EncoderState::NotIncluded) => Err(Error::unsupported(format!(
                "{} is not part of the installed FFmpeg version.",
                info.name
            ))),
            // Not tested yet. Opening it shows whether it works.
            _ => Ok(vec![info]),
        };
    }
    let list: Vec<_> = reports
        .iter()
        .filter(|r| r.codec == codec && r.is_available())
        .filter_map(|r| crate::find_encoder(&r.id))
        .collect();
    if list.is_empty() {
        return Err(Error::unsupported(
            "No encoder for this video format works on this computer. Choose H.264 instead.",
        ));
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_cached_until_the_key_changes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("sub/cache.json");
        let mut calls = 0;
        let mut run = |key: &str| {
            let list = detect(Some(&cache), key, |info| {
                calls += 1;
                if info.id == "h264_nvenc" {
                    EncoderState::Failed {
                        reason: "no".into(),
                    }
                } else {
                    EncoderState::Available { fps: 300 }
                }
            });
            assert_eq!(list.len(), ENCODERS.len());
            (calls, list)
        };
        let (first, a) = run("driver 1");
        let (second, b) = run("driver 1");
        assert_eq!((first, second), (ENCODERS.len(), ENCODERS.len()));
        assert_eq!(a, b);
        assert_eq!(run("driver 2").0, ENCODERS.len() * 2);
    }

    #[test]
    fn the_card_that_composes_the_picture_also_encodes_it() {
        let mut reports: Vec<_> = ENCODERS
            .iter()
            .map(|e| EncoderReport::new(e, EncoderState::Available { fps: 300 }))
            .collect();
        let original = reports.clone();
        let mut first = |card, codec| {
            sort_by_preference(&mut reports, card);
            let list = choose(&reports, codec, None).unwrap();
            [list[0].id, list[1].id, list[2].id]
        };
        let (h264, hevc) = (VideoCodec::H264, VideoCodec::Hevc);
        let intel = Some(EncoderFamily::Qsv);
        assert_eq!(first(intel, h264), ["h264_qsv", "h264_nvenc", "h264_amf"]);
        assert_eq!(first(intel, hevc), ["hevc_qsv", "hevc_nvenc", "hevc_amf"]);
        // The order does not depend on the card that was in use before.
        let amd = Some(EncoderFamily::Amf);
        assert_eq!(first(amd, h264), ["h264_amf", "h264_nvenc", "h264_qsv"]);
        assert_eq!(first(None, h264), ["h264_nvenc", "h264_qsv", "h264_amf"]);
        assert_eq!(reports, original);
        assert!(!sort_by_preference(&mut reports, None));
        assert!(sort_by_preference(&mut reports, intel));
        assert!(!sort_by_preference(&mut reports, intel));
    }

    #[test]
    fn the_best_working_encoder_is_preferred() {
        let reports: Vec<_> = ENCODERS
            .iter()
            .map(|e| {
                EncoderReport::new(
                    e,
                    match e.family {
                        EncoderFamily::Nvenc => EncoderState::Failed {
                            reason: "No card.".into(),
                        },
                        EncoderFamily::X264 | EncoderFamily::X265 => EncoderState::NotIncluded,
                        _ => EncoderState::Available { fps: 120 },
                    },
                )
            })
            .collect();
        let report = reports.iter().find(|r| r.id == "libopenh264").unwrap();
        assert!(report.is_fast_enough(SIZE, FrameRate::whole(60)));
        assert!(!report.is_fast_enough(Size::new(1920, 1080), FrameRate::whole(60)));
        let ids = |wanted| {
            choose(&reports, VideoCodec::H264, wanted)
                .map(|l| l.iter().map(|e| e.id).collect::<Vec<_>>())
        };
        assert_eq!(
            ids(None).unwrap(),
            ["h264_qsv", "h264_amf", "libopenh264", "h264_mf"]
        );
        assert_eq!(ids(Some("h264_mf")).unwrap(), ["h264_mf"]);
        assert!(
            ids(Some("h264_nvenc"))
                .unwrap_err()
                .message
                .contains("No card.")
        );
        assert!(ids(Some("libx264")).is_err());
        assert!(ids(Some("rm -rf")).is_err());
    }
}
