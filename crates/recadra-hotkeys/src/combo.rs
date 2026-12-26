//! Key combinations such as `Ctrl+Shift+F9`.

use std::fmt;
use std::str::FromStr;

use recadra_core::{Error, Result};

/// Names of keys besides letters, digits and function keys, with their virtual key codes.
/// The names follow the `code` values of keyboard events in web pages where possible.
const NAMED: &[(&str, u16)] = &[
    ("Backspace", 0x08),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Pause", 0x13),
    ("Escape", 0x1B),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("PrintScreen", 0x2C),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDecimal", 0x6E),
    ("NumDivide", 0x6F),
    ("ScrollLock", 0x91),
    ("MediaNext", 0xB0),
    ("MediaPrevious", 0xB1),
    ("MediaStop", 0xB2),
    ("MediaPlayPause", 0xB3),
    ("Semicolon", 0xBA),
    ("Equal", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Slash", 0xBF),
    ("Backquote", 0xC0),
    ("BracketLeft", 0xDB),
    ("Backslash", 0xDC),
    ("BracketRight", 0xDD),
    ("Quote", 0xDE),
];

const F1: u16 = 0x70;
const NUM0: u16 = 0x60;

/// Modifiers and one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Virtual key code of Windows.
    pub key: u16,
}

fn key_code(name: &str) -> Option<u16> {
    if let [c] = name.as_bytes()
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_uppercase() as u16);
    }
    let number = |prefix: &str| {
        let digits = name
            .strip_prefix(prefix)
            .or(name.strip_prefix(&prefix.to_lowercase()))?;
        digits
            .parse::<u16>()
            .ok()
            .filter(|_| !digits.starts_with(['0', '+']) || digits == "0")
    };
    if let Some(n) = number("F").filter(|n| (1..=24).contains(n)) {
        return Some(F1 + n - 1);
    }
    if let Some(n) = number("Num").filter(|n| *n <= 9) {
        return Some(NUM0 + n);
    }
    NAMED
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, code)| *code)
}

fn key_name(code: u16) -> String {
    match code {
        0x30..=0x39 | 0x41..=0x5A => char::from(code as u8).to_string(),
        F1..=0x87 => format!("F{}", code - F1 + 1),
        NUM0..=0x69 => format!("Num{}", code - NUM0),
        _ => NAMED
            .iter()
            .find(|(_, c)| *c == code)
            .map_or_else(|| format!("Key{code}"), |(name, _)| (*name).to_owned()),
    }
}

impl KeyCombo {
    pub fn is_function_key(&self) -> bool {
        (F1..=0x87).contains(&self.key)
    }

    /// Keys that enter text or control the cursor, so programs need them.
    pub fn is_typing_key(&self) -> bool {
        matches!(
            self.key,
            0x08 | 0x09 | 0x0D | 0x1B | 0x20..=0x28 | 0x2D | 0x2E
                | 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDE
        )
    }
}

impl FromStr for KeyCombo {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut combo = Self {
            ctrl: false,
            alt: false,
            shift: false,
            key: 0,
        };
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default();
        for part in parts {
            let modifier = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut combo.ctrl,
                "alt" => &mut combo.alt,
                "shift" => &mut combo.shift,
                "win" | "super" | "meta" | "cmd" => {
                    return Err(Error::invalid(
                        "Combinations with the Windows key are reserved for Windows.",
                    ));
                }
                _ => return Err(unknown(text)),
            };
            if std::mem::replace(modifier, true) {
                return Err(unknown(text));
            }
        }
        combo.key = key_code(key).ok_or_else(|| {
            if matches!(
                key.to_ascii_lowercase().as_str(),
                "ctrl" | "alt" | "shift" | ""
            ) {
                Error::invalid("Press another key together with Ctrl, Alt or Shift.")
            } else {
                unknown(text)
            }
        })?;
        Ok(combo)
    }
}

fn unknown(text: &str) -> Error {
    let short: String = text.chars().take(40).collect();
    Error::invalid(format!(
        "\"{short}\" is not a key combination that can be used."
    ))
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (active, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if active {
                f.write_str(name)?;
            }
        }
        f.write_str(&key_name(self.key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn combinations_are_read_and_written() {
        for (input, output, key) in [
            ("ctrl + shift + f9", "Ctrl+Shift+F9", 0x78),
            ("Shift+Alt+Control+m", "Ctrl+Alt+Shift+M", 0x4D),
            ("F24", "F24", 0x87),
            ("num0", "Num0", 0x60),
            ("Ctrl+7", "Ctrl+7", 0x37),
            ("Alt+numadd", "Alt+NumAdd", 0x6B),
            ("Pause", "Pause", 0x13),
            ("Ctrl+BracketLeft", "Ctrl+BracketLeft", 0xDB),
        ] {
            let combo: KeyCombo = input.parse().unwrap();
            assert_eq!(
                (combo.to_string().as_str(), combo.key),
                (output, key),
                "{input}"
            );
        }
    }

    #[test]
    fn unusable_texts_are_rejected() {
        for bad in [
            "",
            "Ctrl",
            "Ctrl+",
            "F25",
            "F0",
            "F01",
            "Num10",
            "Ctrl+Ctrl+A",
            "A+B",
            "Ä",
        ] {
            assert!(bad.parse::<KeyCombo>().is_err(), "{bad}");
        }
        let error = "Win+R".parse::<KeyCombo>().unwrap_err();
        assert!(error.message.contains("reserved for Windows"));
    }

    proptest! {
        #[test]
        fn any_text_is_handled(text in ".{0,30}") {
            if let Ok(combo) = text.parse::<KeyCombo>() {
                prop_assert_eq!(combo.to_string().parse::<KeyCombo>().unwrap(), combo);
            }
        }
    }
}
