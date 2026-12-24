//! Diagnostics: log output, removal of secrets, crash reports and measurements.
//!
//! Everything stays on this computer. Reports are written only when the user asks
//! for them, or when the application crashes, and are never uploaded.

pub mod crash;
pub mod logging;
pub mod redact;
pub mod system;

pub use crash::{crash_reports, install_panic_hook};
pub use logging::{LogBuffer, LogEntry, LogLevel, init};
pub use redact::{redact, register_secret};
pub use system::{SystemInfo, SystemLoad, SystemMonitor, free_disk_space};
