//! Until version 0.2.0 the program was called Rift Studio. What it stored is copied once.
//! The old data stays, because the old program may still be installed.

use recadra_core::{APP_NAME, FORMER_NAME, Result};
use recadra_diagnostics::register_secret;
use recadra_project::{ProjectStore, StreamServer};
use recadra_streaming::{SecretStore, former_key_name, key_name};

use crate::event::{Notice, NoticeLevel};

fn copy_key(profile: &str, secrets: &dyn SecretStore) -> Result<()> {
    let name = key_name(profile, StreamServer::First);
    if secrets.read(&name)?.is_some() {
        return Ok(()); // It is newer than the old one.
    }
    if let Some(key) = secrets.read(&former_key_name(profile))? {
        register_secret(&key);
        secrets.write(&name, &key)?;
    }
    Ok(())
}

/// Copies settings, scenes, plugins and stream keys. Returns what the user should know.
pub(crate) fn take_over(store: &ProjectStore, secrets: &dyn SecretStore) -> Option<Notice> {
    let copied = store.paths().take_over();
    match &copied {
        Ok(true) => tracing::info!("the data of the former name was copied"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e.log_line(), "the former data was not copied"),
    }
    let mut problem = None;
    for profile in store.former_profiles() {
        if let Err(e) = copy_key(profile.as_str(), secrets) {
            tracing::warn!(error = %e.log_line(), "a stream key was not copied");
            problem = Some(e.message);
        }
        // From now on, the key has only the new name. One that is deleted does not come back.
        if let Err(e) = store.renew_profile(&profile) {
            tracing::warn!(error = %e.log_line(), "a profile was not renewed");
        }
    }
    const KEY: &str = "Enter it again in Settings > Streaming.";
    let (level, message, detail) = match (copied, problem) {
        (Ok(false), None) => return None,
        (Ok(true), None) => (
            NoticeLevel::Info,
            format!(
                "{FORMER_NAME} is now called {APP_NAME}. Everything you had set up was copied."
            ),
            None,
        ),
        (Ok(true), problem) => (
            NoticeLevel::Warning,
            format!(
                "{FORMER_NAME} is now called {APP_NAME}. Your settings and scenes were copied, \
                 but not the stream key. {KEY}"
            ),
            problem,
        ),
        (Ok(false), problem) => (
            NoticeLevel::Warning,
            format!("The stream key of {FORMER_NAME} could not be copied. {KEY}"),
            problem,
        ),
        (Err(e), _) => (
            NoticeLevel::Warning,
            format!(
                "{FORMER_NAME} is now called {APP_NAME}. Not everything you had set up could be \
                 copied."
            ),
            Some(e.message),
        ),
    };
    Some(Notice {
        level,
        message,
        detail,
        action: None,
    })
}
