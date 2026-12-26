//! Recording file names built from a template.

use std::path::{Path, PathBuf};

use recadra_core::{Error, FrameRate, Result, Size};
use time::OffsetDateTime;

/// Values available to a template.
#[derive(Debug, Clone)]
pub struct FilenameContext {
    pub time: OffsetDateTime,
    pub scene: String,
    pub profile: String,
    pub size: Size,
    pub fps: FrameRate,
}

/// Fields a template may contain, with a short description for the UI.
pub const FIELDS: &[(&str, &str)] = &[
    ("date", "2026-01-31"),
    ("time", "14-05-09"),
    ("year", "2026"),
    ("month", "01"),
    ("day", "31"),
    ("hour", "14"),
    ("minute", "05"),
    ("second", "09"),
    ("scene", "Name of the current scene"),
    ("profile", "Name of the active profile"),
    ("resolution", "1920x1080"),
    ("fps", "60"),
];

/// Longest file name without extension. Leaves room for a suffix within the 255
/// character limit of NTFS.
const MAX_CHARS: usize = 180;

#[derive(Debug, Clone)]
pub struct FilenameTemplate {
    parts: Vec<Part>,
}

#[derive(Debug, Clone)]
enum Part {
    Text(String),
    Field(&'static str),
}

impl FilenameTemplate {
    pub const DEFAULT: &'static str = "{date} {time}";

    /// Parses a template such as `{date} {scene}`.
    pub fn parse(template: &str) -> Result<Self> {
        let mut parts = Vec::new();
        let mut rest = template.trim();
        if rest.is_empty() {
            return Err(Error::invalid("Enter a file name pattern."));
        }
        while let Some(open) = rest.find(['{', '}']) {
            if rest[open..].starts_with('}') {
                return Err(Error::invalid(
                    "The file name pattern has a \"}\" without a \"{\".",
                ));
            }
            let close = rest[open..]
                .find('}')
                .map(|i| i + open)
                .ok_or_else(|| Error::invalid("The file name pattern has an unclosed \"{\"."))?;
            if open > 0 {
                parts.push(Part::Text(rest[..open].to_owned()));
            }
            let name = &rest[open + 1..close];
            let field = FIELDS.iter().find(|(f, _)| *f == name).ok_or_else(|| {
                let known: Vec<_> = FIELDS.iter().map(|(f, _)| format!("{{{f}}}")).collect();
                Error::invalid(format!(
                    "\"{{{name}}}\" is not a known field. Available: {}.",
                    known.join(" ")
                ))
            })?;
            parts.push(Part::Field(field.0));
            rest = &rest[close + 1..];
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_owned()));
        }
        for part in &parts {
            if let Part::Text(text) = part
                && let Some(bad) = text.chars().find(|c| is_forbidden(*c))
            {
                return Err(Error::invalid(format!(
                    "File names cannot contain \"{bad}\"."
                )));
            }
        }
        Ok(Self { parts })
    }

    /// Fills in the template. The result is always a valid Windows file name.
    pub fn render(&self, ctx: &FilenameContext) -> String {
        let t = ctx.time;
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Field(field) => out.push_str(&match *field {
                    "date" => format!("{:04}-{:02}-{:02}", t.year(), t.month() as u8, t.day()),
                    "time" => format!("{:02}-{:02}-{:02}", t.hour(), t.minute(), t.second()),
                    "year" => format!("{:04}", t.year()),
                    "month" => format!("{:02}", t.month() as u8),
                    "day" => format!("{:02}", t.day()),
                    "hour" => format!("{:02}", t.hour()),
                    "minute" => format!("{:02}", t.minute()),
                    "second" => format!("{:02}", t.second()),
                    "scene" => ctx.scene.clone(),
                    "profile" => ctx.profile.clone(),
                    "resolution" => ctx.size.to_string(),
                    "fps" => ctx.fps.to_string(),
                    _ => String::new(),
                }),
            }
        }
        sanitize(&out)
    }
}

fn is_forbidden(c: char) -> bool {
    c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// Makes any text usable as a Windows file name.
pub fn sanitize(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| if is_forbidden(c) { '_' } else { c })
        .take(MAX_CHARS)
        .collect();
    // Windows ignores trailing dots and spaces, which would change the name.
    let mut name = replaced.trim().trim_end_matches(['.', ' ']).to_owned();
    if name.is_empty() {
        name = "Recording".into();
    }
    // Device names are reserved, with or without an extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n.chars().collect::<Vec<_>>()[..],
                ['0'..='9' | '¹' | '²' | '³']
            )
        })
    };
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
    {
        name.insert(0, '_');
    }
    name
}

/// `dir\name.ext`, with a number added if that file already exists.
pub fn unique_path(dir: &Path, name: &str, extension: &str) -> PathBuf {
    let first = dir.join(format!("{name}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2u32..)
        .map(|n| dir.join(format!("{name} ({n}).{extension}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use time::macros::datetime;

    fn ctx(scene: &str) -> FilenameContext {
        FilenameContext {
            time: datetime!(2026-01-31 14:05:09 UTC),
            scene: scene.into(),
            profile: "Main".into(),
            size: Size::new(1920, 1080),
            fps: FrameRate::new(60000, 1001),
        }
    }

    fn render(template: &str, scene: &str) -> String {
        FilenameTemplate::parse(template)
            .unwrap()
            .render(&ctx(scene))
    }

    #[test]
    fn fields_are_filled_in() {
        assert_eq!(render(FilenameTemplate::DEFAULT, ""), "2026-01-31 14-05-09");
        assert_eq!(
            render("{scene} {resolution}@{fps} {year}{month}{day}", "Intro"),
            "Intro 1920x1080@59.94 20260131"
        );
    }

    #[test]
    fn mistakes_in_the_template_are_explained() {
        for bad in ["", "  ", "{date", "date}", "{nope}", "a/b", "a:b", "..\\x"] {
            assert!(
                FilenameTemplate::parse(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn scene_names_cannot_escape_the_folder() {
        assert_eq!(render("{scene}", r"..\..\Windows"), ".._.._Windows");
        assert_eq!(render("{scene}", "a/b:c"), "a_b_c");
    }

    #[test]
    fn reserved_and_empty_names_are_changed() {
        assert_eq!(sanitize("CON"), "_CON");
        assert_eq!(sanitize("nul.txt"), "_nul.txt");
        assert_eq!(sanitize("COM1"), "_COM1");
        assert_eq!(sanitize("COM10"), "COM10");
        assert_eq!(sanitize("Console"), "Console");
        assert_eq!(sanitize("... "), "Recording");
        assert_eq!(sanitize("Name. . "), "Name");
    }

    #[test]
    fn existing_files_are_never_chosen() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            unique_path(dir.path(), "a", "mkv"),
            dir.path().join("a.mkv")
        );
        std::fs::write(dir.path().join("a.mkv"), "").unwrap();
        std::fs::write(dir.path().join("a (2).mkv"), "").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a", "mkv"),
            dir.path().join("a (3).mkv")
        );
    }

    proptest! {
        #[test]
        fn any_scene_name_gives_a_valid_file_name(scene in ".{0,300}") {
            let name = render("{scene}", &scene);
            prop_assert!(!name.is_empty() && name.chars().count() <= MAX_CHARS + 1);
            prop_assert!(!name.chars().any(is_forbidden));
            prop_assert!(!name.ends_with(['.', ' ']));
        }
    }
}
