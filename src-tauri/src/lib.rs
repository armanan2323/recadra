//! The desktop program: a window, dialogs and the start of the application. Everything
//! else is in `rift_app`.

mod instance;
mod window;

use std::process::ExitCode;
use std::sync::Arc;

use rift_app::{Options, Studio, show_error};
use rift_core::{Context, Error, Result};
use rift_encoding::detect::{PROBE_SWITCH, handle_probe_switch, probe_isolated};
use rift_ffmpeg::SearchPaths;
use rift_project::AppPaths;
use rift_streaming::CredentialManager;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{RunEvent, State};

use crate::window::MainWindow;

/// Runs a command of the user interface. See `rift_app::command` for the list.
#[tauri::command]
async fn call(command: String, arguments: Value, studio: State<'_, Arc<Studio>>) -> Result<Value> {
    let studio = studio.inner().clone();
    // Commands can wait for devices, files or the user.
    tauri::async_runtime::spawn_blocking(move || rift_app::call(&studio, &command, arguments))
        .await
        .unwrap_or_else(|e| Err(Error::internal("The command failed.").with_detail(e.to_string())))
}

/// Connects the user interface, which receives all events from now on.
#[tauri::command]
fn subscribe(events: Channel<rift_app::AppEvent>, window: State<'_, Arc<MainWindow>>) {
    window.connect(events);
}

/// The first content is visible.
#[tauri::command]
fn show_window(window: State<'_, Arc<MainWindow>>) {
    window.show();
}

/// Used by the uninstaller, see `src-tauri/installer.nsh`.
const DELETE_KEYS_SWITCH: &str = "--delete-stream-keys";

pub fn run() -> ExitCode {
    let mut arguments = std::env::args().skip(1).peekable();
    if arguments.peek().is_some_and(|a| a == PROBE_SWITCH) {
        // This process only tests one encoder. The folder comes from the environment.
        let _ = rift_ffmpeg::load(&SearchPaths::default());
        handle_probe_switch(arguments, &std::env::temp_dir());
        return ExitCode::SUCCESS;
    }
    if arguments.peek().is_some_and(|a| a == DELETE_KEYS_SWITCH) {
        let result = AppPaths::detect()
            .and_then(|paths| rift_app::delete_stream_keys(&paths, &CredentialManager));
        return ExitCode::from(u8::from(result.is_err()));
    }
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e.log_line(), "the program cannot start");
            show_error(&e);
            ExitCode::FAILURE
        }
    }
}

fn start() -> Result<()> {
    let paths = AppPaths::detect()?;
    let Some(instance) = instance::claim(&paths.config)? else {
        return Ok(());
    };
    let logs = paths.logs_dir();
    let log = rift_diagnostics::init(&logs)?;
    rift_diagnostics::install_panic_hook(&logs, log.clone());
    rift_ffmpeg::set_log_redactor(rift_diagnostics::redact);
    rift_devices::init_com();

    let window = Arc::new(MainWindow::new(paths.webview_dir()));
    let program = std::env::current_exe().context("The program was not found.")?;
    let studio = Studio::start(Options {
        paths,
        log,
        host: window.clone(),
        secrets: Box::new(CredentialManager),
        probe: Arc::new(move |info| probe_isolated(&program, info)),
        software: false,
    })?;

    let (for_setup, for_exit) = (window.clone(), window.clone());
    let app = tauri::Builder::default()
        .manage(studio.clone())
        .manage(window)
        .invoke_handler(tauri::generate_handler![call, subscribe, show_window])
        .setup(move |app| {
            for_setup.create(app.handle(), &studio)?;
            instance.on_repeated_start(move || for_setup.show())?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|e| {
            Error::internal("The window could not be created.").with_detail(e.to_string())
        })?;
    app.run(move |_, event| {
        // The window can be replaced while the program continues.
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
            && !for_exit.is_quitting()
        {
            api.prevent_exit();
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_uninstaller_finds_the_data_folders() {
        let config = include_str!("../tauri.conf.json");
        let config: serde_json::Value = serde_json::from_str(config).unwrap();
        assert_eq!(config["identifier"], rift_core::APP_ID);
        assert_eq!(config["productName"], rift_core::APP_NAME);
    }
}
