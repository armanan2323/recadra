//! The desktop program: a window, dialogs and the start of the application. Everything
//! else is in `recadra_app`.

mod instance;
mod media;
mod window;

use std::process::ExitCode;
use std::sync::Arc;

use recadra_app::{Options, Studio, show_error, windows_language};
use recadra_core::{Context, Error, Result, set_language};
use recadra_encoding::detect::{PROBE_SWITCH, handle_probe_switch, probe_isolated};
use recadra_ffmpeg::SearchPaths;
use recadra_project::AppPaths;
use recadra_streaming::CredentialManager;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{RunEvent, State};

use crate::window::MainWindow;

/// Runs a command of the user interface. See `recadra_app::command` for the list.
#[tauri::command]
async fn call(command: String, arguments: Value, studio: State<'_, Arc<Studio>>) -> Result<Value> {
    let studio = studio.inner().clone();
    // Commands can wait for devices, files or the user.
    tauri::async_runtime::spawn_blocking(move || recadra_app::call(&studio, &command, arguments))
        .await
        .unwrap_or_else(|e| Err(Error::internal("The command failed.").with_detail(e.to_string())))
}

/// Connects the user interface, which receives all events from now on.
#[tauri::command]
fn subscribe(events: Channel<recadra_app::AppEvent>, window: State<'_, Arc<MainWindow>>) {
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
        let _ = recadra_ffmpeg::load(&SearchPaths::default());
        handle_probe_switch(arguments, &std::env::temp_dir());
        return ExitCode::SUCCESS;
    }
    if arguments.peek().is_some_and(|a| a == DELETE_KEYS_SWITCH) {
        let result = AppPaths::detect()
            .and_then(|paths| recadra_app::delete_stream_keys(&paths, &CredentialManager));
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
    let system_language = windows_language();
    set_language(system_language);
    let paths = AppPaths::detect()?;
    let Some(instance) = instance::claim(&paths.config)? else {
        return Ok(());
    };
    let logs = paths.logs_dir();
    let log = recadra_diagnostics::init(&logs)?;
    recadra_diagnostics::install_panic_hook(&logs, log.clone());
    recadra_ffmpeg::set_log_redactor(recadra_diagnostics::redact);
    recadra_devices::init_com();

    let window = Arc::new(MainWindow::new(paths.webview_dir()));
    let program = std::env::current_exe().context("The program was not found.")?;
    let studio = Studio::start(Options {
        paths,
        log,
        host: window.clone(),
        secrets: Box::new(CredentialManager),
        probe: Arc::new(move |info| probe_isolated(&program, info)),
        system_language,
        software: false,
    })?;

    let (for_setup, for_exit) = (window.clone(), window.clone());
    let for_media = studio.clone();
    let app = tauri::Builder::default()
        .manage(studio.clone())
        .manage(window)
        .invoke_handler(tauri::generate_handler![call, subscribe, show_window])
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, move |_, request, responder| {
            let studio = for_media.clone();
            // Files and decoders take time.
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(media::answer(&studio, &request));
            });
        })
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
        assert_eq!(config["identifier"], recadra_core::APP_ID);
        assert_eq!(config["productName"], recadra_core::APP_NAME);
    }

    #[test]
    fn the_page_may_only_load_its_own_files_and_recordings() {
        let config = include_str!("../tauri.conf.json");
        let config: serde_json::Value = serde_json::from_str(config).unwrap();
        let policy = config["app"]["security"]["csp"].as_str().unwrap();
        let recordings = format!("http://{}.localhost", crate::media::SCHEME);
        for rule in policy.split(';') {
            let mut words = rule.split_whitespace();
            let kind = words.next().unwrap();
            for source in words {
                let allowed = match kind {
                    "img-src" | "media-src" => source == recordings || source == "data:",
                    "connect-src" => matches!(source, "ipc:" | "http://ipc.localhost"),
                    "style-src" => source == "'unsafe-inline'",
                    _ => false,
                };
                assert!(allowed || source == "'self'", "{kind} {source}");
            }
        }
    }
}
