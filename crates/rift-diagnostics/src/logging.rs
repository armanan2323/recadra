//! Log output to files and to the in-app log viewer.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use rift_core::{Context as _, Result};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::{EnvFilter, Layer};
use ts_rs::TS;

use crate::redact::redact;

/// Lines kept for the log viewer.
const MEMORY_LINES: usize = 3000;
/// A log file is closed at this size and a new one started.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// Older files beyond this number are removed at startup.
const KEEP_FILES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl From<&tracing::Level> for LogLevel {
    fn from(level: &tracing::Level) -> Self {
        match *level {
            tracing::Level::ERROR => Self::Error,
            tracing::Level::WARN => Self::Warn,
            tracing::Level::INFO => Self::Info,
            tracing::Level::DEBUG => Self::Debug,
            tracing::Level::TRACE => Self::Trace,
        }
    }
}

/// One line in the log viewer. Secrets are already removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogEntry {
    /// Increases by one per entry, so the viewer can ask for new ones only.
    pub seq: u64,
    /// Local time as `2026-01-31 14:05:09.123`.
    pub time: String,
    pub level: LogLevel,
    /// Module that wrote the entry.
    pub target: String,
    pub message: String,
}

impl LogEntry {
    pub fn line(&self) -> String {
        let level = match self.level {
            LogLevel::Error => "ERROR",
            LogLevel::Warn => "WARN ",
            LogLevel::Info => "INFO ",
            LogLevel::Debug => "DEBUG",
            LogLevel::Trace => "TRACE",
        };
        format!("{} {level} {}: {}", self.time, self.target, self.message)
    }
}

struct LogFile {
    dir: PathBuf,
    file: Option<File>,
    written: u64,
}

impl LogFile {
    fn write(&mut self, line: &str) {
        if self.file.is_none() || self.written > MAX_FILE_BYTES {
            let name = format!("rift-studio-{}.log", file_stamp());
            self.file = File::options()
                .create(true)
                .append(true)
                .open(self.dir.join(name))
                .ok();
            self.written = 0;
        }
        // A failing log must never stop the application, so errors end here.
        if let Some(file) = &mut self.file
            && file
                .write_all(line.as_bytes())
                .and_then(|()| file.write_all(b"\r\n"))
                .is_ok()
        {
            self.written += line.len() as u64 + 2;
        }
    }
}

struct Shared {
    entries: Mutex<VecDeque<LogEntry>>,
    file: Mutex<LogFile>,
    seq: AtomicU64,
}

/// Access to recent log entries.
#[derive(Clone)]
pub struct LogBuffer(Arc<Shared>);

impl LogBuffer {
    fn new(dir: PathBuf) -> Self {
        Self(Arc::new(Shared {
            entries: Mutex::new(VecDeque::with_capacity(MEMORY_LINES)),
            file: Mutex::new(LogFile {
                dir,
                file: None,
                written: 0,
            }),
            seq: AtomicU64::new(1),
        }))
    }

    /// Entries newer than `after`, oldest first.
    pub fn since(&self, after: u64) -> Vec<LogEntry> {
        self.0
            .entries
            .lock()
            .iter()
            .filter(|e| e.seq > after)
            .cloned()
            .collect()
    }

    /// Recent warnings and errors, newest first.
    pub fn problems(&self, limit: usize) -> Vec<LogEntry> {
        let entries = self.0.entries.lock();
        entries
            .iter()
            .rev()
            .filter(|e| e.level <= LogLevel::Warn)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Writes the entries in memory to a file chosen by the user.
    pub fn export(&self, path: &Path) -> Result<()> {
        let text: String = self.since(0).iter().map(|e| e.line() + "\r\n").collect();
        fs::write(path, text).context("The log could not be saved.")
    }

    fn push(&self, level: LogLevel, target: &str, message: &str) {
        let entry = LogEntry {
            seq: self.0.seq.fetch_add(1, Ordering::Relaxed),
            time: stamp(),
            level,
            target: target.to_owned(),
            message: redact(message),
        };
        self.0.file.lock().write(&entry.line());
        let mut entries = self.0.entries.lock();
        if entries.len() == MEMORY_LINES {
            entries.pop_front();
        }
        entries.push_back(entry);
    }
}

fn local_time() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

fn stamp() -> String {
    let t = local_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.year(),
        t.month() as u8,
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

pub(crate) fn file_stamp() -> String {
    stamp().replace([' ', ':'], "-").replace('.', "-")
}

/// Collects the message and appends other fields as `name=value`.
#[derive(Default)]
struct Collect {
    message: String,
    fields: String,
}

impl Visit for Collect {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        // Writing to a string cannot fail.
        let _ = match field.name() {
            "message" => write!(self.message, "{value:?}"),
            name => write!(self.fields, " {name}={value:?}"),
        };
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }
}

struct BufferLayer(LogBuffer);

impl<S: Subscriber> Layer<S> for BufferLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut text = Collect::default();
        event.record(&mut text);
        let meta = event.metadata();
        text.message.push_str(&text.fields);
        self.0
            .push(meta.level().into(), meta.target(), &text.message);
    }
}

fn remove_old_files(dir: &Path) {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            // Only files written by this module.
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("rift-studio-") && name.ends_with(".log")
        })
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(KEEP_FILES - 1);
    for old in &files[..excess] {
        let _ = fs::remove_file(old);
    }
}

/// Starts logging to `dir`. The level can be changed with the `RIFT_LOG`
/// environment variable, for example `RIFT_LOG=debug`.
pub fn init(dir: &Path) -> Result<LogBuffer> {
    fs::create_dir_all(dir).context("The log folder could not be created.")?;
    remove_old_files(dir);
    let buffer = LogBuffer::new(dir.to_path_buf());
    let filter =
        EnvFilter::try_from_env("RIFT_LOG").unwrap_or_else(|_| EnvFilter::new("info,wgpu=warn"));
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(BufferLayer(buffer.clone()));
    // Fails only when a subscriber is already set, as in tests. Logging then goes there.
    let _ = tracing::subscriber::set_global_default(subscriber);
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_filtered_ordered_and_written_to_disk() {
        let dir = tempfile::tempdir().unwrap();
        let log = LogBuffer::new(dir.path().to_path_buf());
        let subscriber = tracing_subscriber::registry().with(BufferLayer(log.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(size = 5, name = "x", "started");
            tracing::error!("rtmp://host/app/secretkey refused");
        });
        let all = log.since(0);
        assert_eq!(all[0].message, "started size=5 name=x");
        assert_eq!(all[1].message, "rtmp://host/app/[hidden] refused");
        assert_eq!(log.since(all[0].seq).len(), 1);
        assert_eq!(log.problems(10).len(), 1);

        let file = fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let text = fs::read_to_string(file).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains("secretkey"));

        let export = dir.path().join("out.txt");
        log.export(&export).unwrap();
        assert!(fs::read_to_string(export).unwrap().contains("started"));
    }

    #[test]
    fn memory_use_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let log = LogBuffer::new(dir.path().to_path_buf());
        for _ in 0..MEMORY_LINES + 50 {
            log.push(LogLevel::Info, "t", "m");
        }
        assert_eq!(log.since(0).len(), MEMORY_LINES);
    }

    #[test]
    fn only_old_log_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..15 {
            fs::write(dir.path().join(format!("rift-studio-{n:02}.log")), "x").unwrap();
        }
        fs::write(dir.path().join("notes.txt"), "keep").unwrap();
        remove_old_files(dir.path());
        assert!(dir.path().join("notes.txt").exists());
        assert!(!dir.path().join("rift-studio-00.log").exists());
        assert!(dir.path().join("rift-studio-14.log").exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), KEEP_FILES);
    }
}
