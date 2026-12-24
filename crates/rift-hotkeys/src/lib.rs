//! Hotkeys.
//!
//! Combinations that work in every program are registered with Windows by
//! [`GlobalHotkeys`]. Those that only work inside Rift Studio are handled by its window.

mod combo;
mod global;
mod rules;

pub use combo::KeyCombo;
pub use global::GlobalHotkeys;
pub use rules::{HotkeyProblem, check, find_problems};
