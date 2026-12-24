//! State of a running input, shared by video and audio sources.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What an input is doing right now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum InputStatus {
    /// Opened, but nothing has been received yet.
    #[default]
    Starting,
    Live,
    /// Working, but there is nothing to show or hear at the moment.
    Waiting {
        reason: String,
    },
    /// Not available. It is tried again automatically.
    Failed {
        reason: String,
    },
}
