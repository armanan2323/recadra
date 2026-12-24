//! The list of recordings made with Rift Studio.

use std::path::Path;

use rift_core::{Error, RecordingId, Result, Size};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use ts_rs::TS;

/// Entries kept in the list. Files are never touched when old entries drop out.
const MAX_ENTRIES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RecordingState {
    /// Being written right now.
    Recording,
    Complete,
    /// Rift Studio or Windows stopped before the file was finalized.
    Interrupted,
    /// Writing ended with an error. The file may be playable up to that point.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecordingVideo {
    pub codec: String,
    pub encoder: String,
    pub size: Size,
    pub fps: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecordingEntry {
    pub id: RecordingId,
    pub path: String,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub started_at: OffsetDateTime,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub video: RecordingVideo,
    pub state: RecordingState,
    /// Why the recording failed or what was repaired.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Library {
    /// Newest first.
    pub entries: Vec<RecordingEntry>,
}

impl Library {
    pub fn add(&mut self, entry: RecordingEntry) {
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }

    pub fn get(&self, id: &RecordingId) -> Result<&RecordingEntry> {
        self.entries
            .iter()
            .find(|e| e.id == *id)
            .ok_or_else(missing)
    }

    pub fn get_mut(&mut self, id: &RecordingId) -> Result<&mut RecordingEntry> {
        self.entries
            .iter_mut()
            .find(|e| e.id == *id)
            .ok_or_else(missing)
    }

    /// Removes an entry from the list. The file stays where it is.
    pub fn forget(&mut self, id: &RecordingId) -> Result<()> {
        self.get(id)?;
        self.entries.retain(|e| e.id != *id);
        Ok(())
    }

    /// Finds recordings that were still being written when the application ended
    /// last time and marks them as interrupted. Returns the affected entries.
    pub fn mark_interrupted(&mut self) -> Vec<RecordingEntry> {
        let mut found = Vec::new();
        self.entries.retain_mut(|entry| {
            if entry.state != RecordingState::Recording {
                return true;
            }
            match std::fs::metadata(Path::new(&entry.path)) {
                // Nothing was written, so there is nothing to recover.
                Err(_) => false,
                Ok(meta) if meta.len() == 0 => false,
                Ok(meta) => {
                    entry.state = RecordingState::Interrupted;
                    entry.size_bytes = meta.len();
                    found.push(entry.clone());
                    true
                }
            }
        });
        found
    }
}

fn missing() -> Error {
    Error::not_found("The recording is no longer in the list.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, state: RecordingState) -> RecordingEntry {
        RecordingEntry {
            id: RecordingId::new(),
            path: path.into(),
            started_at: OffsetDateTime::UNIX_EPOCH,
            duration_ms: 0,
            size_bytes: 0,
            video: RecordingVideo {
                codec: "h264".into(),
                encoder: "test".into(),
                size: Size::new(1920, 1080),
                fps: 60.0,
            },
            state,
            note: None,
        }
    }

    #[test]
    fn unfinished_recordings_are_detected_after_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mkv");
        std::fs::write(&file, b"partial").unwrap();
        let empty = dir.path().join("b.mkv");
        std::fs::write(&empty, b"").unwrap();

        let mut lib = Library::default();
        lib.add(entry(file.to_str().unwrap(), RecordingState::Recording));
        lib.add(entry(empty.to_str().unwrap(), RecordingState::Recording));
        lib.add(entry(r"Z:\gone.mkv", RecordingState::Recording));
        lib.add(entry(r"Z:\old.mkv", RecordingState::Complete));

        let found = lib.mark_interrupted();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].size_bytes, 7);
        assert_eq!(lib.entries.len(), 2);
        assert!(lib.mark_interrupted().is_empty());
        assert!(file.exists(), "files are never removed");
    }

    #[test]
    fn the_list_is_capped_and_newest_first() {
        let mut lib = Library::default();
        for n in 0..MAX_ENTRIES + 10 {
            lib.add(entry(&n.to_string(), RecordingState::Complete));
        }
        assert_eq!(lib.entries.len(), MAX_ENTRIES);
        assert_eq!(lib.entries[0].path, (MAX_ENTRIES + 9).to_string());
    }

    #[test]
    fn forgetting_unknown_entries_is_an_error() {
        let mut lib = Library::default();
        assert!(lib.forget(&RecordingId::new()).is_err());
    }
}
