//! Which combinations may be used, and conflicts between them.

use recadra_core::{Error, Result};
use recadra_project::{HotkeyBinding, HotkeyScope};
use serde::Serialize;
use ts_rs::TS;

use crate::combo::KeyCombo;

/// Handled by Windows itself, whatever program is in front.
const WINDOWS: &[&str] = &[
    "Ctrl+Alt+Delete",
    "Ctrl+Shift+Escape",
    "Ctrl+Escape",
    "Alt+Escape",
    "Alt+Tab",
    "Alt+Shift+Tab",
    "Ctrl+Alt+Tab",
    "Alt+Space",
    "Alt+F4",
    "PrintScreen",
    "Alt+PrintScreen",
];

/// Used in almost every program. Taking them away everywhere would be a nasty surprise.
const EVERYWHERE: &[&str] = &[
    "Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z", "Ctrl+S", "Ctrl+F", "Ctrl+N",
    "Ctrl+O", "Ctrl+P", "Ctrl+T", "Ctrl+W",
];

/// Shortcuts with a fixed meaning inside Recadra.
const IN_APP: &[&str] = &[
    "Ctrl+A",
    "Ctrl+C",
    "Ctrl+V",
    "Ctrl+X",
    "Ctrl+Z",
    "Ctrl+Shift+Z",
    "Ctrl+Y",
    "Ctrl+D",
    "Ctrl+Comma",
    "F1",
    "F2",
    "F10",
    "Shift+F10",
    "Delete",
];

fn is_one_of(combo: &KeyCombo, list: &[&str]) -> bool {
    list.iter()
        .any(|text| text.parse::<KeyCombo>().is_ok_and(|c| c == *combo))
}

/// Explains why a combination cannot be used.
pub fn check(combo: &KeyCombo, scope: HotkeyScope) -> Result<()> {
    let reject = |message: String| Err(Error::invalid(message));
    if is_one_of(combo, WINDOWS) {
        return reject(format!("{combo} is reserved for Windows."));
    }
    let modified = combo.ctrl || combo.alt;
    match scope {
        HotkeyScope::Global => {
            if combo.to_string() == "F12" {
                return reject(format!(
                    "{combo} is reserved for debuggers. Add Ctrl, Alt or Shift."
                ));
            }
            if is_one_of(combo, EVERYWHERE) {
                return reject(format!(
                    "{combo} is used by almost every program. Choose another combination, or let \
                     it work only inside Recadra."
                ));
            }
            if !modified && combo.is_typing_key() {
                return reject(format!(
                    "{combo} is needed for typing in other programs. Add Ctrl or Alt."
                ));
            }
        }
        HotkeyScope::Application => {
            // Tab, Enter, Escape, Space and the arrows operate the controls.
            let navigation = matches!(combo.key, 0x09 | 0x0D | 0x1B | 0x20..=0x28);
            if is_one_of(combo, IN_APP) || (!modified && navigation) {
                return reject(format!(
                    "{combo} already has a fixed meaning inside Recadra."
                ));
            }
        }
    }
    Ok(())
}

/// Something that keeps a hotkey from working.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct HotkeyProblem {
    /// Position in the list of hotkeys.
    pub index: u32,
    pub message: String,
    /// The hotkey that uses the same keys.
    pub conflict: Option<u32>,
}

/// Finds invalid combinations and those that are used twice.
pub fn find_problems(bindings: &[HotkeyBinding]) -> Vec<HotkeyProblem> {
    let mut problems = Vec::new();
    let combos: Vec<Option<KeyCombo>> = bindings
        .iter()
        .enumerate()
        .map(|(n, binding)| {
            let checked = binding
                .keys
                .parse::<KeyCombo>()
                .and_then(|combo| check(&combo, binding.scope).map(|()| combo));
            checked
                .map_err(|e| {
                    problems.push(HotkeyProblem {
                        index: n as u32,
                        message: e.message,
                        conflict: None,
                    });
                })
                .ok()
        })
        .collect();
    for (n, combo) in combos.iter().enumerate() {
        let Some(combo) = combo else { continue };
        let first = combos[..n]
            .iter()
            .position(|other| other.as_ref() == Some(combo));
        if let Some(first) = first {
            problems.push(HotkeyProblem {
                index: n as u32,
                message: format!("{combo} is already used for another action."),
                conflict: Some(first as u32),
            });
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use recadra_project::HotkeyAction;

    fn allowed(keys: &str, scope: HotkeyScope) -> bool {
        check(&keys.parse().unwrap(), scope).is_ok()
    }

    #[test]
    fn typing_and_system_shortcuts_stay_free() {
        for keys in [
            "Ctrl+Shift+F9",
            "F9",
            "Shift+F12",
            "Num5",
            "Alt+1",
            "Ctrl+Alt+R",
            "Pause",
        ] {
            assert!(allowed(keys, HotkeyScope::Global), "{keys}");
        }
        for keys in [
            "A",
            "Shift+A",
            "Space",
            "Left",
            "F12",
            "Alt+F4",
            "Alt+Tab",
            "Ctrl+C",
            "PrintScreen",
            "Ctrl+Alt+Delete",
            "Shift+Comma",
        ] {
            assert!(!allowed(keys, HotkeyScope::Global), "{keys}");
        }
    }

    #[test]
    fn inside_the_program_single_keys_are_fine() {
        for keys in ["R", "Shift+M", "F12", "Ctrl+S", "1"] {
            assert!(allowed(keys, HotkeyScope::Application), "{keys}");
        }
        for keys in ["Tab", "Enter", "Shift+Left", "Delete", "Ctrl+Z", "Alt+F4"] {
            assert!(!allowed(keys, HotkeyScope::Application), "{keys}");
        }
    }

    #[test]
    fn conflicts_name_the_other_hotkey() {
        let bind = |action, keys: &str, scope| HotkeyBinding {
            action,
            keys: keys.into(),
            scope,
        };
        let problems = find_problems(&[
            bind(HotkeyAction::StartRecording, "Ctrl+F9", HotkeyScope::Global),
            bind(HotkeyAction::Screenshot, "nonsense+", HotkeyScope::Global),
            bind(HotkeyAction::NextScene, "ctrl+f9", HotkeyScope::Application),
            bind(HotkeyAction::PreviousScene, "Ctrl+F10", HotkeyScope::Global),
        ]);
        assert_eq!(problems.len(), 2);
        assert_eq!((problems[0].index, problems[0].conflict), (1, None));
        assert_eq!((problems[1].index, problems[1].conflict), (2, Some(0)));
    }
}
