//! COM and Media Foundation initialisation.

use std::sync::OnceLock;

use rift_core::{Context, Result};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFStartup};
use windows::Win32::System::Com::CoIncrementMTAUsage;

/// Makes COM available on the current thread.
///
/// Creates the multi-threaded apartment of the process and keeps it until the end, so
/// that objects stay valid when they outlive the thread that created them. Threads
/// without an apartment of their own belong to it automatically. A thread that uses the
/// single-threaded model, such as the UI thread, keeps it. All interfaces used by Rift
/// Studio work in both models.
pub fn init_com() {
    static KEPT: OnceLock<bool> = OnceLock::new();
    KEPT.get_or_init(|| {
        // SAFETY: no preconditions. Deliberately never decremented.
        match unsafe { CoIncrementMTAUsage() } {
            Ok(_) => true,
            Err(e) => {
                tracing::error!(error = %e, "COM is not available");
                false
            }
        }
    });
}

/// Starts Media Foundation once per process. It stays active until the end.
pub fn start_media_foundation() -> Result<()> {
    static STARTED: OnceLock<Result<()>> = OnceLock::new();
    STARTED
        .get_or_init(|| {
            init_com();
            // SAFETY: no preconditions. Deliberately never shut down, because other
            // threads may still release their objects during process exit.
            unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.context(
                "Windows media features are missing. On Windows N editions, install the \
                 Media Feature Pack.",
            )
        })
        .clone()
}
