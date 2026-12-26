//! Information about devices and the diagnostics report.

use std::fmt::Write;

use recadra_core::{APP_NAME, Error, InputStatus, Result};
use recadra_devices::{
    AudioDeviceInfo, AudioFlow, CameraInfo, DisplayInfo, WindowInfo, camera_formats,
    list_audio_devices, list_cameras, list_displays, list_windows,
};
use recadra_diagnostics::{LogEntry, SystemInfo, crash_reports, redact};
use recadra_encoding::EncoderState;
use recadra_scenes::CameraFormat;
use recadra_video::{AdapterInfo, list_adapters, list_fonts};

use crate::event::{Notice, NoticeAction, NoticeLevel};
use crate::shell;
use crate::studio::{FileFilter, Studio};

/// Files that can be chosen for sources and settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FileChoice {
    Image,
    Media,
    Folder,
}

pub(crate) const IMAGES: FileFilter = FileFilter {
    name: "Images",
    extensions: &["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"],
};
pub(crate) const MEDIA: FileFilter = FileFilter {
    name: "Video and audio",
    extensions: &[
        "mp4", "mkv", "mov", "webm", "avi", "m4v", "ts", "flv", "wmv", "mpg", "mpeg", "mp3", "wav",
        "flac", "ogg", "opus", "m4a", "aac",
    ],
};
const TEXT: FileFilter = FileFilter {
    name: "Text file",
    extensions: &["txt"],
};

fn describe(status: &InputStatus) -> String {
    match status {
        InputStatus::Starting => "starting".into(),
        InputStatus::Live => "live".into(),
        InputStatus::Waiting { reason } => format!("waiting: {reason}"),
        InputStatus::Failed { reason } => format!("failed: {reason}"),
    }
}

/// One line for an error instead of a list.
fn or_problem<T>(result: Result<Vec<T>>, line: impl Fn(&T) -> String) -> String {
    match result {
        Ok(list) if list.is_empty() => "  none\n".into(),
        Ok(list) => list
            .iter()
            .map(|item| format!("  {}\n", line(item)))
            .collect(),
        Err(e) => format!("  not available: {}\n", e.log_line()),
    }
}

impl Studio {
    // Devices

    pub fn displays(&self) -> Result<Vec<DisplayInfo>> {
        list_displays()
    }

    pub fn windows(&self) -> Result<Vec<WindowInfo>> {
        list_windows()
    }

    pub fn cameras(&self) -> Result<Vec<CameraInfo>> {
        list_cameras()
    }

    pub fn camera_formats(&self, camera: String) -> Result<Vec<CameraFormat>> {
        camera_formats(&camera)
    }

    pub fn audio_devices(&self, flow: AudioFlow) -> Result<Vec<AudioDeviceInfo>> {
        list_audio_devices(flow)
    }

    pub fn fonts(&self) -> Result<Vec<String>> {
        list_fonts()
    }

    pub fn adapters(&self) -> Result<Vec<AdapterInfo>> {
        list_adapters()
    }

    /// Asks for a file or folder.
    pub fn choose_file(&self, choice: FileChoice) -> Result<Option<String>> {
        let path = match choice {
            FileChoice::Image => self.host.open_file("Choose an image", IMAGES),
            FileChoice::Media => self.host.open_file("Choose a media file", MEDIA),
            FileChoice::Folder => self.host.open_folder("Choose a folder"),
        };
        Ok(path.map(|p| p.display().to_string()))
    }

    // Log

    /// Log entries after the given number.
    pub fn logs(&self, after: u64) -> Result<Vec<LogEntry>> {
        Ok(self.log.since(after))
    }

    /// Asks for a file and writes the log of this session to it.
    pub fn export_log(&self) -> Result<()> {
        if let Some(path) = self.host.save_file("Save log", "recadra-log.txt", TEXT) {
            self.log.export(&path)?;
            self.saved(path);
        }
        Ok(())
    }

    pub fn open_logs_folder(&self) -> Result<()> {
        shell::open_folder(&self.store.paths().logs_dir())
    }

    fn saved(&self, path: std::path::PathBuf) {
        let message = format!("Saved as {}.", shell::file_name(&path));
        let action = Some(NoticeAction::RevealFile {
            file: self.remember_file(path),
        });
        self.events.notice(Notice {
            level: NoticeLevel::Success,
            message,
            detail: None,
            action,
        });
    }

    // Report

    /// Describes the computer and the state of the application. Nothing is sent anywhere.
    pub fn diagnostics(&self) -> Result<String> {
        self.report()
            .map_err(|_| Error::internal("The report could not be created."))
    }

    /// Asks for a file and writes the report to it.
    pub fn export_diagnostics(&self) -> Result<()> {
        let name = "recadra-diagnostics.txt";
        if let Some(path) = self.host.save_file("Save diagnostics report", name, TEXT) {
            std::fs::write(&path, self.diagnostics()?.replace('\n', "\r\n"))?;
            self.saved(path);
        }
        Ok(())
    }

    fn report(&self) -> std::result::Result<String, std::fmt::Error> {
        let mut out = String::new();
        let system = SystemInfo::collect();
        let (settings, profile, collection, encoders, load) = {
            let s = self.state.lock();
            let encoders = s.encoders.clone();
            (
                s.settings.clone(),
                s.profile.clone(),
                s.collection.clone(),
                encoders,
                s.load,
            )
        };
        writeln!(out, "{APP_NAME} {} diagnostics report", self.info.version)?;
        writeln!(out, "\nComputer")?;
        writeln!(out, "  {}", system.os)?;
        writeln!(out, "  {}, {} threads", system.cpu, system.cpu_threads)?;
        writeln!(out, "  {} MB memory", system.memory_mb)?;

        writeln!(out, "\nGraphics cards")?;
        out += &or_problem(list_adapters(), |a| {
            format!(
                "{}, driver {}, {} MB, {} display{}{}",
                a.name,
                if a.driver.is_empty() {
                    "unknown"
                } else {
                    &a.driver
                },
                a.dedicated_memory_mb,
                a.outputs,
                if a.outputs == 1 { "" } else { "s" },
                if a.drives_primary {
                    ", main display"
                } else {
                    ""
                }
            )
        });
        writeln!(out, "\nDisplays")?;
        out += &or_problem(list_displays(), |d| {
            format!(
                "{}, {} x {} at {} Hz, scale {} %{}",
                d.name,
                d.width,
                d.height,
                (d.refresh_hz * 100.0).round() / 100.0,
                (d.scale * 100.0).round(),
                if d.primary { ", main display" } else { "" }
            )
        });
        writeln!(out, "\nCapture")?;
        let graphics_capture = recadra_capture::wgc::is_supported();
        writeln!(out, "  Windows Graphics Capture: {}", yes(graphics_capture))?;
        writeln!(out, "\nCameras")?;
        out += &or_problem(list_cameras(), |c| {
            let formats = camera_formats(&c.id).unwrap_or_default();
            let best = formats
                .iter()
                .max_by_key(|f| (f.size.width * f.size.height, f.fps.num));
            let best = best.map_or_else(String::new, |f| {
                format!(
                    ", up to {} x {} at {:.0} fps",
                    f.size.width,
                    f.size.height,
                    f.fps.as_f64()
                )
            });
            format!("{}, {} formats{best}", c.name, formats.len())
        });
        let device = |d: &AudioDeviceInfo| {
            format!("{}{}", d.name, if d.is_default { " (default)" } else { "" })
        };
        writeln!(out, "\nMicrophones and other inputs")?;
        out += &or_problem(list_audio_devices(AudioFlow::Input), device);
        writeln!(out, "\nPlayback devices")?;
        out += &or_problem(list_audio_devices(AudioFlow::Output), device);

        writeln!(out, "\nFFmpeg")?;
        match (&self.info.ffmpeg, &self.info.ffmpeg_problem) {
            (Some(f), _) => {
                writeln!(out, "  {}, {}", f.version, f.license)?;
                writeln!(out, "  {}", f.directory)?;
            }
            (None, problem) => {
                writeln!(out, "  {}", problem.as_deref().unwrap_or("not available"))?;
            }
        }
        writeln!(
            out,
            "\nEncoders{}",
            if encoders.testing {
                " (still testing)"
            } else {
                ""
            }
        )?;
        for e in &encoders.reports {
            let state = match &e.state {
                EncoderState::Available { fps } => format!("works, {fps} fps at 1280 x 720"),
                EncoderState::NotIncluded => "not part of this FFmpeg version".into(),
                EncoderState::Failed { reason } => format!("does not work. {reason}"),
            };
            writeln!(out, "  {} ({}): {state}", e.name, e.id)?;
        }

        writeln!(out, "\nProfile")?;
        let v = &profile.video;
        writeln!(
            out,
            "  Canvas {} x {}, output {} x {}, {:.2} fps",
            v.base.width,
            v.base.height,
            v.output.width,
            v.output.height,
            v.fps.as_f64()
        )?;
        let a = &profile.audio;
        writeln!(out, "  Sound {} Hz, {:?}", a.sample_rate, a.channels)?;
        let r = &profile.recording;
        writeln!(
            out,
            "  Recording {:?}, {}, encoder {}, {:?}, {}",
            r.container,
            r.video.codec.label(),
            r.video.encoder.as_deref().unwrap_or("automatic"),
            r.video.rate_control,
            r.audio_codec.label()
        )?;
        let s = &profile.streaming;
        writeln!(
            out,
            "  Streaming {}, encoder {}, {:?}, server {}",
            s.video.codec.label(),
            s.video.encoder.as_deref().unwrap_or("automatic"),
            s.video.rate_control,
            // The address can say more about somebody than a report should.
            if s.server.is_empty() {
                "not set"
            } else {
                "set"
            }
        )?;
        writeln!(
            out,
            "  Graphics card {}, {} hotkeys, {} plugins switched on",
            settings.graphics_adapter.as_deref().unwrap_or("automatic"),
            settings.hotkeys.len(),
            settings.enabled_plugins.len()
        )?;

        let status = self.engine.status();
        let g = &status.graphics;
        writeln!(out, "\nState")?;
        writeln!(
            out,
            "  Rendering on {}",
            if g.adapter.is_empty() {
                "nothing"
            } else {
                &g.adapter
            }
        )?;
        if let Some(problem) = &g.problem {
            writeln!(out, "  Problem: {problem}")?;
        }
        writeln!(
            out,
            "  {:.1} fps, {:.2} ms per frame, {} frames left out",
            g.fps, g.frame_ms, g.lagged
        )?;
        let replay = self.replay.status();
        writeln!(
            out,
            "  Replay {}: {} of {} s, {} MB",
            if self.replay.is_off() { "off" } else { "on" },
            replay.length_ms / 1000,
            profile.recording.replay_seconds,
            replay.memory_bytes >> 20
        )?;
        let m = &status.mixer;
        writeln!(
            out,
            "  Sound: {} blocks, {} underruns, {} skipped, {} rejected",
            m.blocks, m.underruns, m.skipped, m.rejected
        )?;
        if let Some(l) = load {
            writeln!(
                out,
                "  Processor {:.0} % ({:.0} % in total), {} MB memory, GPU {}, video encoder {}",
                l.cpu_app,
                l.cpu_total,
                l.memory_app_mb,
                percent(l.gpu_render),
                percent(l.gpu_encode)
            )?;
        }
        // Names of sources are up to the user and may be private.
        writeln!(out, "\nSources in use")?;
        let kind = |id| {
            collection.source(id).map_or_else(
                |_| "unknown".into(),
                |s| s.kind.type_id().default_name().to_owned(),
            )
        };
        for s in &g.sources {
            let size = s
                .size
                .map_or_else(String::new, |s| format!(", {} x {}", s.width, s.height));
            writeln!(out, "  {}{size}: {}", kind(&s.source), describe(&s.status))?;
        }
        for i in &status.audio {
            let format = i
                .device
                .as_ref()
                .map_or_else(String::new, |d| format!(", {}", d.format));
            writeln!(
                out,
                "  {}{format}: {}",
                kind(&i.source),
                describe(&i.status)
            )?;
        }

        writeln!(out, "\nPlugins")?;
        out += &or_problem(Ok(self.plugins.list()), |p| {
            let version = p.manifest.as_ref().map_or("", |m| m.version.as_str());
            let problem = p.problem.as_deref().unwrap_or("");
            format!(
                "{} {version}, {} {problem}",
                p.id,
                if p.enabled { "on" } else { "off" }
            )
        });
        let crashes = crash_reports(&self.store.paths().logs_dir());
        writeln!(out, "\nCrash reports: {}", crashes.len())?;
        if let Some(text) = crashes
            .first()
            .and_then(|p| std::fs::read_to_string(p).ok())
        {
            for line in text.lines().take(40) {
                writeln!(out, "  {line}")?;
            }
        }
        writeln!(out, "\nRecent warnings and errors")?;
        out += &or_problem(Ok(self.log.problems(50)), LogEntry::line);
        Ok(redact(&out))
    }
}

fn yes(value: bool) -> &'static str {
    if value { "available" } else { "not available" }
}

fn percent(value: Option<f32>) -> String {
    value.map_or_else(|| "unknown".into(), |v| format!("{v:.0} %"))
}
