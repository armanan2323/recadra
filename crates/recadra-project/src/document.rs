//! Versioned JSON documents with migrations and recovery from backups.

use std::fs;
use std::path::Path;

use recadra_core::{Context, Error, ErrorKind, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::atomic;

/// Largest document that is read. Protects against opening an unrelated file.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Converts the data of one version to the next.
pub type Migration = fn(Value) -> Result<Value>;

/// A document type with its version history.
pub struct Format {
    /// Identifies the content, for example `recadra/profile`.
    pub name: &'static str,
    /// The same until version 0.2.0. Such files can be read.
    pub former: &'static str,
    /// What the user calls it, for messages.
    pub label: &'static str,
    /// `migrations[n]` converts version `n + 1` to version `n + 2`.
    pub migrations: &'static [Migration],
}

/// Result of loading a document.
#[derive(Debug)]
pub struct Loaded<T> {
    pub value: T,
    /// Set when the file was damaged and a backup was used instead.
    pub recovered: Option<String>,
}

impl Format {
    pub const fn version(&self) -> u32 {
        self.migrations.len() as u32 + 1
    }

    /// Whether a file was saved under the former name.
    pub fn is_former(&self, bytes: &[u8]) -> bool {
        #[derive(Deserialize)]
        struct Header {
            format: String,
        }
        serde_json::from_slice::<Header>(bytes).is_ok_and(|h| h.format == self.former)
    }

    pub fn to_bytes<T: Serialize>(&self, value: &T) -> Result<Vec<u8>> {
        let document = serde_json::json!({
            "format": self.name,
            "version": self.version(),
            "data": value,
        });
        serde_json::to_vec_pretty(&document)
            .map_err(|e| Error::internal("The data could not be saved.").with_detail(e.to_string()))
    }

    pub fn from_bytes<T: DeserializeOwned>(&self, bytes: &[u8]) -> Result<T> {
        let damaged = |detail: String| {
            Error::invalid(format!("This is not a valid {} file.", self.label)).with_detail(detail)
        };
        let mut document: Value =
            serde_json::from_slice(bytes).map_err(|e| damaged(e.to_string()))?;
        match document.get("format").and_then(Value::as_str) {
            Some(name) if name == self.name || name == self.former => {}
            Some(name) => return Err(damaged(format!("format is {name}"))),
            None => return Err(damaged("format is missing".into())),
        }
        let version = document
            .get("version")
            .and_then(Value::as_u64)
            .filter(|v| *v >= 1)
            .ok_or_else(|| damaged("version is missing".into()))?;
        if version > self.version() as u64 {
            return Err(Error::unsupported(format!(
                "This {} was saved by a newer version of Recadra.",
                self.label
            ))
            .with_detail(format!(
                "version {version}, supported up to {}",
                self.version()
            )));
        }
        let mut data = document
            .get_mut("data")
            .map(Value::take)
            .ok_or_else(|| damaged("data is missing".into()))?;
        for migrate in &self.migrations[version as usize - 1..] {
            data = migrate(data)?;
        }
        serde_json::from_value(data).map_err(|e| damaged(e.to_string()))
    }

    pub fn save<T: Serialize>(&self, path: &Path, value: &T) -> Result<()> {
        atomic::write_atomic(path, &self.to_bytes(value)?)
    }

    /// Reads a file without touching backups. Used for imports.
    pub fn read<T: DeserializeOwned>(&self, path: &Path) -> Result<T> {
        self.from_bytes(&read_limited(path)?)
    }

    /// Loads a document. A damaged file is set aside and the newest readable
    /// backup is used instead. Returns `None` when the file does not exist.
    pub fn load<T: DeserializeOwned>(&self, path: &Path) -> Result<Option<Loaded<T>>> {
        let bytes = match read_limited(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let error = match self.from_bytes(&bytes) {
            Ok(value) => {
                if let Err(e) = atomic::back_up(path, &bytes) {
                    tracing::warn!(error = %e.log_line(), "backup failed");
                }
                return Ok(Some(Loaded {
                    value,
                    recovered: None,
                }));
            }
            // A newer version is not damage. Falling back to an old backup and
            // saving it would destroy the newer data.
            Err(e) if e.kind == ErrorKind::Unsupported => return Err(e),
            Err(e) => e,
        };
        tracing::warn!(file = %path.display(), error = %error.log_line(), "document is damaged");
        for backup in atomic::backups(path) {
            let Ok(value) = read_limited(&backup).and_then(|b| self.from_bytes(&b)) else {
                continue;
            };
            let aside = path.with_extension("damaged.json");
            let _ = fs::rename(path, &aside);
            return Ok(Some(Loaded {
                value,
                recovered: Some(format!(
                    "The {} file was damaged. An earlier version was restored.",
                    self.label
                )),
            }));
        }
        Err(error)
    }
}

fn read_limited(path: &Path) -> Result<Vec<u8>> {
    let message = || {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("\"{name}\" could not be read.")
    };
    let size = fs::metadata(path).context(message())?.len();
    if size > MAX_BYTES {
        return Err(Error::invalid("The file is too large.").with_detail(format!("{size} bytes")));
    }
    fs::read(path).context(message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Shape {
        width: u32,
        label: String,
    }

    /// Version 1 stored `w`. Version 2 renamed it. Version 3 added `label`.
    const FORMAT: Format = Format {
        name: "test/shape",
        former: "old/shape",
        label: "shape",
        migrations: &[
            |mut v| {
                let w = v.get("w").cloned().unwrap_or_default();
                v["width"] = w;
                Ok(v)
            },
            |mut v| {
                v["label"] = Value::from("none");
                Ok(v)
            },
        ],
    };

    fn shape(width: u32) -> Shape {
        Shape {
            width,
            label: "none".into(),
        }
    }

    #[test]
    fn old_versions_are_migrated_step_by_step() {
        let v1 = br#"{"format":"test/shape","version":1,"data":{"w":7}}"#;
        assert_eq!(FORMAT.from_bytes::<Shape>(v1).unwrap(), shape(7));
        let v2 = br#"{"format":"test/shape","version":2,"data":{"width":8}}"#;
        assert_eq!(FORMAT.from_bytes::<Shape>(v2).unwrap(), shape(8));
    }

    #[test]
    fn newer_and_foreign_files_are_refused() {
        let newer = br#"{"format":"test/shape","version":9,"data":{}}"#;
        let err = FORMAT.from_bytes::<Shape>(newer).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unsupported);
        for bad in [
            &b"{}"[..],
            b"not json",
            br#"{"format":"other","version":1,"data":{}}"#,
        ] {
            assert_eq!(
                FORMAT.from_bytes::<Shape>(bad).unwrap_err().kind,
                ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn the_former_name_is_read_but_not_written() {
        let former = br#"{"format":"old/shape","version":3,"data":{"width":7,"label":"none"}}"#;
        assert!(FORMAT.is_former(former));
        let shape = FORMAT.from_bytes::<Shape>(former).unwrap();
        let saved = FORMAT.to_bytes(&shape).unwrap();
        assert!(!FORMAT.is_former(&saved));
        assert_eq!(FORMAT.from_bytes::<Shape>(&saved).unwrap(), shape);
        assert!(!String::from_utf8(saved).unwrap().contains("old/shape"));
    }

    #[test]
    fn missing_files_are_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            FORMAT
                .load::<Shape>(&dir.path().join("none.json"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn damaged_files_are_replaced_by_the_newest_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        FORMAT.save(&path, &shape(1)).unwrap();
        FORMAT.load::<Shape>(&path).unwrap(); // creates a backup
        std::thread::sleep(std::time::Duration::from_millis(3));
        FORMAT.save(&path, &shape(2)).unwrap();
        FORMAT.load::<Shape>(&path).unwrap();
        fs::write(&path, b"{ truncated").unwrap();

        let loaded = FORMAT.load::<Shape>(&path).unwrap().unwrap();
        assert_eq!(loaded.value, shape(2));
        assert!(loaded.recovered.is_some());
        assert!(
            dir.path().join("s.damaged.json").exists(),
            "the damaged file must be kept"
        );
    }

    #[test]
    fn a_newer_file_is_never_replaced_by_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        FORMAT.save(&path, &shape(1)).unwrap();
        FORMAT.load::<Shape>(&path).unwrap();
        fs::write(&path, br#"{"format":"test/shape","version":9,"data":{}}"#).unwrap();
        assert!(FORMAT.load::<Shape>(&path).is_err());
        assert!(path.exists());
    }

    #[test]
    fn damage_without_a_backup_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        fs::write(&path, b"garbage").unwrap();
        assert!(FORMAT.load::<Shape>(&path).is_err());
        assert_eq!(
            fs::read(&path).unwrap(),
            b"garbage",
            "the file must not be touched"
        );
    }
}
