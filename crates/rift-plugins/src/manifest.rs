//! `plugin.json`, the description of a plugin.

use std::path::Path;

use rift_core::{Context, Error, Result};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Version of the interface between Rift Studio and plugins.
pub const API_VERSION: u32 = 1;

pub(crate) const FILE_NAME: &str = "plugin.json";

const MAX_MANIFEST_BYTES: u64 = 64 << 10;
const MAX_PARAMS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PluginKind {
    /// Changes the sound of the sources it is added to.
    AudioFilter,
}

/// Abilities beyond processing sound. The user sees them before installing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PluginPermission {
    /// Write short messages to the log of Rift Studio.
    Log,
}

/// A setting that the user can change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PluginParam {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Distance between two values, or 0 for any value.
    #[serde(default)]
    pub step: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PluginManifest {
    /// Version of the plugin interface.
    pub api: u32,
    /// Unique name such as `com.example.tremolo`.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    pub kind: PluginKind,
    /// File name of the WebAssembly module next to the manifest.
    pub module: String,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub params: Vec<PluginParam>,
}

/// Only the version is read first, so that newer plugins get a helpful message.
#[derive(Deserialize)]
struct Header {
    api: u32,
}

/// Device names that Windows does not allow as file names, with any extension.
fn is_reserved(name: &str) -> bool {
    let numbered = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    matches!(name, "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

fn is_id(id: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    };
    let first = id.split('.').next().unwrap_or("");
    id.len() <= 64 && id.contains('.') && id.split('.').all(part) && !is_reserved(first)
}

fn check_text(text: &str, max: usize, required: bool, what: &str) -> Result<()> {
    if required && text.trim().is_empty() {
        return Err(Error::invalid(format!("{what} is missing in plugin.json.")));
    }
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(Error::invalid(format!(
            "{what} in plugin.json is too long or contains control characters."
        )));
    }
    Ok(())
}

impl PluginManifest {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let what = "The file plugin.json could not be read.";
        if std::fs::metadata(path).context(what)?.len() > MAX_MANIFEST_BYTES {
            return Err(Error::invalid("The file plugin.json is too large."));
        }
        Self::parse(&std::fs::read_to_string(path).context(what)?)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let invalid = |e: serde_json::Error| {
            Error::invalid("The file plugin.json is not valid.").with_detail(e.to_string())
        };
        // Some editors add a byte order mark.
        let text = text.trim_start_matches('\u{feff}');
        let Header { api } = serde_json::from_str(text).map_err(invalid)?;
        if api != API_VERSION {
            return Err(Error::unsupported(format!(
                "The plugin uses version {api} of the plugin interface. This version of Rift \
                 Studio supports version {API_VERSION}."
            )));
        }
        let manifest: Self = serde_json::from_str(text).map_err(invalid)?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<()> {
        if !is_id(&self.id) {
            return Err(Error::invalid(
                "The plugin id must look like com.example.name, with lowercase letters, digits \
                 and hyphens.",
            ));
        }
        check_text(&self.name, 60, true, "The name")?;
        check_text(&self.version, 32, true, "The version")?;
        check_text(&self.author, 100, false, "The author")?;
        check_text(&self.description, 500, false, "The description")?;
        check_text(&self.license, 100, false, "The license")?;
        let stem = self.module.strip_suffix(".wasm").unwrap_or("");
        let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
        if stem.is_empty()
            || stem.len() > 64
            || !stem.bytes().all(plain)
            || is_reserved(&stem.to_ascii_lowercase())
        {
            return Err(Error::invalid(
                "The module must be the name of a .wasm file next to plugin.json.",
            ));
        }
        if self.params.len() > MAX_PARAMS {
            return Err(Error::invalid(format!(
                "A plugin can have at most {MAX_PARAMS} settings."
            )));
        }
        for (n, p) in self.params.iter().enumerate() {
            let id_ok = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
            if p.id.is_empty() || p.id.len() > 32 || !p.id.bytes().all(id_ok) {
                return Err(Error::invalid(
                    "Ids of settings consist of lowercase letters, digits and underscores.",
                ));
            }
            if self.params[..n].iter().any(|other| other.id == p.id) {
                return Err(Error::invalid(format!(
                    "The setting \"{}\" exists twice.",
                    p.id
                )));
            }
            check_text(&p.name, 40, true, "The name of a setting")?;
            check_text(&p.unit, 10, false, "The unit of a setting")?;
            let finite = [p.min, p.max, p.default, p.step]
                .iter()
                .all(|v| v.is_finite());
            if !finite || p.min >= p.max || !(p.min..=p.max).contains(&p.default) || p.step < 0.0 {
                return Err(Error::invalid(format!(
                    "The setting \"{}\" has an unusable range or default value.",
                    p.id
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(change: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut value = serde_json::json!({
            "api": 1,
            "id": "com.example.demo",
            "name": "Demo",
            "version": "1.0.0",
            "kind": "audio_filter",
            "module": "demo.wasm",
            "params": [{"id": "rate", "name": "Rate", "min": 0.0, "max": 1.0, "default": 0.5}]
        });
        change(&mut value);
        value.to_string()
    }

    #[test]
    fn a_minimal_manifest_is_enough() {
        let manifest = PluginManifest::parse(&format!("\u{feff}{}", text(|_| {}))).unwrap();
        assert_eq!(manifest.params[0].step, 0.0);
        assert!(manifest.permissions.is_empty());
    }

    #[test]
    fn mistakes_and_dangerous_values_are_rejected() {
        type Change = fn(&mut serde_json::Value);
        let cases: [(Change, &str); 12] = [
            (|v| v["api"] = 2.into(), "version 2"),
            (|v| v["id"] = "../evil.x".into(), "plugin id"),
            (|v| v["id"] = "con.evil".into(), "plugin id"),
            (|v| v["id"] = "single".into(), "plugin id"),
            (|v| v["name"] = " ".into(), "name is missing"),
            (|v| v["name"] = "a\u{7}b".into(), "control characters"),
            (
                |v| v["module"] = "../../x.wasm".into(),
                "next to plugin.json",
            ),
            (|v| v["module"] = "x.dll".into(), "next to plugin.json"),
            (
                |v| v["permissions"] = serde_json::json!(["files"]),
                "not valid",
            ),
            (|v| v["params"][0]["default"] = 2.0.into(), "unusable range"),
            (|v| v["params"][0]["id"] = "A b".into(), "Ids of settings"),
            (|v| v["kind"] = "native".into(), "not valid"),
        ];
        for (change, expected) in cases {
            let error = PluginManifest::parse(&text(change)).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{expected}: {}",
                error.message
            );
        }
        assert!(PluginManifest::parse("[]").is_err());
    }
}
