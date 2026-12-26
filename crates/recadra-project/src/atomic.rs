//! Crash-safe file replacement.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use recadra_core::{Context, Result};

/// Number of earlier versions kept per document.
const KEEP_BACKUPS: usize = 10;

/// Writes `bytes` to `path` so that a crash or power loss leaves either the old or
/// the new content, never a mixture.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let describe = || format!("\"{}\" could not be saved.", file_label(path));
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).context(describe())?;
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("tmp-{}-{unique}", std::process::id()));
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        // The data must be on disk before the rename makes it visible.
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.context(describe())
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn backup_dir(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Backups of `path`, newest first.
pub fn backups(path: &Path) -> Vec<PathBuf> {
    let prefix = format!("{}.", file_label(path));
    let mut found: Vec<PathBuf> = fs::read_dir(backup_dir(path))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| file_label(p).starts_with(&prefix))
        .collect();
    // Names end in a sortable timestamp.
    found.sort_unstable_by(|a, b| b.file_name().cmp(&a.file_name()));
    found
}

/// Stores a copy of the current content unless the newest backup is identical.
pub fn back_up(path: &Path, content: &[u8]) -> Result<()> {
    let existing = backups(path);
    if existing.first().and_then(|p| fs::read(p).ok()).as_deref() == Some(content) {
        return Ok(());
    }
    let now = time::OffsetDateTime::now_utc();
    let stamp = now.unix_timestamp_nanos() / 1_000_000;
    let target = backup_dir(path).join(format!("{}.{stamp:015}", file_label(path)));
    write_atomic(&target, content)?;
    for old in existing.iter().skip(KEEP_BACKUPS - 1) {
        let _ = fs::remove_file(old);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_content_and_leaves_no_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("a.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_keeps_the_old_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        // A directory in place of the file makes the final rename fail.
        fs::create_dir(&path).unwrap();
        assert!(write_atomic(&path, b"x").is_err());
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "temporary file left behind"
        );
    }

    #[test]
    fn backups_are_limited_and_skip_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        for n in 0..15u8 {
            back_up(&path, &[n]).unwrap();
            back_up(&path, &[n]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let kept = backups(&path);
        assert_eq!(kept.len(), KEEP_BACKUPS);
        assert_eq!(fs::read(&kept[0]).unwrap(), [14]);
    }
}
