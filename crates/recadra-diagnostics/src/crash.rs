//! Crash reports for programming errors.

use std::backtrace::Backtrace;
use std::fs;
use std::path::{Path, PathBuf};

use recadra_core::{APP_NAME, APP_VERSION};

use crate::logging::{LogBuffer, file_stamp};
use crate::redact::redact;

/// Writes a report next to the logs when a thread panics. Nothing is uploaded.
pub fn install_panic_hook(dir: &Path, log: LogBuffer) {
    let dir = dir.to_path_buf();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let text = report(
            &thread,
            &info.to_string(),
            &Backtrace::force_capture(),
            &log,
        );
        let path = dir.join(format!("crash-{}.txt", file_stamp()));
        let _ = fs::write(&path, text);
        tracing::error!(%thread, "internal error: {info}");
        previous(info);
    }));
}

fn report(thread: &str, cause: &str, trace: &Backtrace, log: &LogBuffer) -> String {
    let recent: Vec<String> = log
        .since(0)
        .iter()
        .rev()
        .take(200)
        .map(|e| e.line())
        .collect();
    let recent: Vec<&str> = recent.iter().rev().map(String::as_str).collect();
    redact(&format!(
        "{APP_NAME} {APP_VERSION} crash report\n\
         This file stays on this computer unless you share it.\n\n\
         Thread: {thread}\nCause: {cause}\n\nBacktrace:\n{trace}\n\nRecent log:\n{}\n",
        recent.join("\n")
    ))
}

/// Crash reports, newest first.
pub fn crash_reports(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("crash-") && n.ends_with(".txt"))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files
}
