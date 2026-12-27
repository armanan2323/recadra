//! The main window.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;
use recadra_app::{Activity, AppEvent, Change, FileFilter, Host, Signal, Studio, on_session_end};
use recadra_core::{APP_NAME, said};
use recadra_project::settings::{Theme, WindowPlacement};
use tauri::image::Image;
use tauri::ipc::Channel;
use tauri::webview::{NewWindowResponse, PermissionResponse};
use tauri::{
    AppHandle, DragDropEvent, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
};
use webview2_com::ProcessFailedEventHandler;

const LABEL: &str = "main";
const DEFAULT_SIZE: (f64, f64) = (1440.0, 900.0);
const MIN_SIZE: (f64, f64) = (940.0, 600.0);

/// The window is shown after this time even if its content did not appear.
const SHOW_ANYWAY: Duration = Duration::from_secs(8);

pub struct MainWindow {
    app: OnceLock<AppHandle>,
    events: Mutex<Option<Channel<AppEvent>>>,
    activity: Mutex<Activity>,
    quitting: AtomicBool,
    webview_dir: PathBuf,
}

fn native(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::Light => Some(tauri::Theme::Light),
        Theme::System => None,
    }
}

/// Only pages of the program itself are shown.
fn is_own_page(url: &Url) -> bool {
    match url.host_str() {
        Some("tauri.localhost") => true,
        Some("localhost") => url.scheme() == "tauri" || cfg!(dev),
        _ => false,
    }
}

/// Colors of the mark on the button in the taskbar, as in the user interface.
const ON_AIR: [u8; 3] = [0xE5, 0x3E, 0x3E];
const REPLAY: [u8; 3] = [0x5F, 0xB3, 0xC8];

/// A dot for the button in the taskbar.
fn dot([r, g, b]: [u8; 3]) -> Image<'static> {
    const SIZE: usize = 32;
    let pixels = (0..SIZE * SIZE).flat_map(|i| {
        let (x, y) = ((i % SIZE) as f32 - 15.5, (i / SIZE) as f32 - 15.5);
        let cover = (13.0 - x.hypot(y)).clamp(0.0, 1.0);
        [r, g, b, (cover * 255.0) as u8]
    });
    Image::new_owned(pixels.collect(), SIZE as u32, SIZE as u32)
}

impl MainWindow {
    pub fn new(webview_dir: PathBuf) -> Self {
        Self {
            app: OnceLock::new(),
            events: Mutex::new(None),
            activity: Mutex::default(),
            quitting: AtomicBool::new(false),
            webview_dir,
        }
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.app.get()?.get_webview_window(LABEL)
    }

    pub fn connect(&self, events: Channel<AppEvent>) {
        *self.events.lock() = Some(events);
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Acquire)
    }

    pub fn show(&self) {
        if let Some(window) = self.window().filter(|_| !self.is_quitting()) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }

    pub fn create(self: &Arc<Self>, app: &AppHandle, studio: &Arc<Studio>) -> tauri::Result<()> {
        let _ = self.app.set(app.clone());
        let theme = studio.theme();
        // The preview is drawn by the graphics card and lies behind the content.
        let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::default())
            .title(APP_NAME)
            .theme(native(theme))
            .inner_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1)
            .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
            .prevent_overflow()
            .center()
            .visible(false)
            .transparent(true)
            .no_redirection_bitmap(true)
            .data_directory(self.webview_dir.clone())
            .browser_accelerator_keys(cfg!(debug_assertions))
            .general_autofill_enabled(false)
            .on_navigation(is_own_page)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .on_permission_request(|_, _| PermissionResponse::Deny)
            .build()?;
        if let Some(placement) = studio.window_placement() {
            restore(&window, placement)?;
        }
        let hwnd = window.hwnd()?.0 as isize;
        studio.attach_window(hwnd);
        let finish = studio.clone();
        on_session_end(hwnd, Box::new(move || finish.shutdown()));

        let (me, studio_events, of) = (self.clone(), studio.clone(), window.clone());
        window.on_window_event(move |event| me.on_event(event, &of, &studio_events));
        self.watch_webview(&window, studio)?;

        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SHOW_ANYWAY);
            if me.window().is_some_and(|w| !w.is_visible().unwrap_or(true)) {
                tracing::error!("the user interface did not appear in time");
                me.show();
            }
        });
        Ok(())
    }

    fn on_event(
        self: &Arc<Self>,
        event: &WindowEvent,
        window: &WebviewWindow,
        studio: &Arc<Studio>,
    ) {
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                let minimized = window.is_minimized().unwrap_or(false);
                studio.set_minimized(minimized);
                if !minimized && let Some(p) = placement(window, studio.window_placement()) {
                    studio.set_window_placement(p);
                }
            }
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                let (studio, paths) = (studio.clone(), paths.clone());
                std::thread::spawn(move || studio.add_files(&paths));
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if studio.may_close() {
                    let _ = window.hide();
                    let studio = studio.clone();
                    // Saves everything, which can take a moment.
                    std::thread::spawn(move || studio.quit());
                }
            }
            _ => {}
        }
    }

    /// Recordings do not depend on the user interface, so it can be started again if
    /// the web view fails.
    fn watch_webview(
        self: &Arc<Self>,
        window: &WebviewWindow,
        studio: &Arc<Studio>,
    ) -> tauri::Result<()> {
        let (me, studio) = (self.clone(), studio.clone());
        window.with_webview(move |webview| {
            let handler = ProcessFailedEventHandler::create(Box::new(move |view, args| {
                let mut kind = Default::default();
                if let Some(args) = args {
                    // SAFETY: a valid object and a place for the result.
                    unsafe { args.ProcessFailedKind(&mut kind)? };
                }
                tracing::error!(kind = kind.0, "a part of the web view failed");
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    if let Some(view) = view {
                        // SAFETY: a valid object on its own thread.
                        unsafe { view.Reload()? };
                    }
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    let (me, studio) = (me.clone(), studio.clone());
                    std::thread::spawn(move || me.replace(&studio));
                }
                Ok(())
            }));
            // SAFETY: called on the thread of the web view, which keeps the handler.
            let added = unsafe {
                let mut token = 0;
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|view| view.add_ProcessFailed(&handler, &mut token))
            };
            if let Err(e) = added {
                tracing::warn!(error = %e, "failures of the web view will not be noticed");
            }
        })
    }

    /// Creates the window again after its web view was lost.
    fn replace(self: &Arc<Self>, studio: &Arc<Studio>) {
        *self.events.lock() = None;
        if let Some(window) = self.window() {
            let _ = window.destroy();
        }
        for _ in 0..200 {
            if self.window().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let Some(app) = self.app.get() else { return };
        if let Err(e) = self.create(app, studio) {
            tracing::error!(error = %e, "the window could not be created again");
        }
    }

    fn show_title(&self, window: &WebviewWindow) {
        let activity = *self.activity.lock();
        let what = match (activity.recording, activity.streaming) {
            (true, true) => "Live and recording",
            (true, false) => "Recording",
            (false, true) => "Live",
            (false, false) if activity.replay => "Replay on",
            (false, false) => {
                let _ = window.set_title(APP_NAME);
                return;
            }
        };
        let _ = window.set_title(&format!("{} - {APP_NAME}", said(what)));
    }

    fn dialog(&self, title: &str) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new().set_title(said(title));
        match self.window() {
            Some(window) => dialog.set_parent(&window),
            None => dialog,
        }
    }
}

impl Host for MainWindow {
    fn event(&self, event: AppEvent) {
        if let (Change::Settings(settings), Some(window)) = (&event.change, self.window()) {
            let _ = window.set_theme(native(settings.theme));
            // It depends on the language.
            self.show_title(&window);
        }
        if let Some(events) = &*self.events.lock()
            && let Err(e) = events.send(event)
        {
            tracing::warn!(error = %e, "an event was not delivered");
        }
    }

    fn activity(&self, activity: Activity) {
        *self.activity.lock() = activity;
        let Some(window) = self.window() else { return };
        self.show_title(&window);
        let color = match activity {
            Activity {
                recording: false,
                streaming: false,
                replay,
            } => replay.then_some(REPLAY),
            _ => Some(ON_AIR),
        };
        let _ = window.set_overlay_icon(color.map(dot));
    }

    fn signal(&self, signal: Signal) {
        recadra_app::signal::play(signal);
    }

    fn open_file(&self, title: &str, filter: FileFilter) -> Option<PathBuf> {
        self.dialog(title)
            .add_filter(said(filter.name), filter.extensions)
            .pick_file()
    }

    fn save_file(&self, title: &str, name: &str, filter: FileFilter) -> Option<PathBuf> {
        let dialog = self
            .dialog(title)
            .add_filter(said(filter.name), filter.extensions);
        let mut path = dialog.set_file_name(name).save_file()?.into_os_string();
        let extension = std::path::Path::new(&path).extension();
        let known = |e: &&str| extension.is_some_and(|x| x.eq_ignore_ascii_case(e));
        if !filter.extensions.iter().any(known) {
            path.push(".");
            path.push(filter.extensions.first()?);
        }
        Some(path.into())
    }

    fn open_folder(&self, title: &str) -> Option<PathBuf> {
        self.dialog(title).pick_folder()
    }

    fn quit(&self) {
        self.quitting.store(true, Ordering::Release);
        if let Some(app) = self.app.get() {
            app.exit(0);
        }
    }
}

/// Where the window is. The size of a maximized window is not of interest.
fn placement(window: &WebviewWindow, last: Option<WindowPlacement>) -> Option<WindowPlacement> {
    if window.is_maximized().ok()? {
        return last.map(|p| WindowPlacement {
            maximized: true,
            ..p
        });
    }
    let (position, size) = (window.outer_position().ok()?, window.inner_size().ok()?);
    Some(WindowPlacement {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: false,
    })
}

/// Moves the window to its last place if that is still on a display.
fn restore(window: &WebviewWindow, place: WindowPlacement) -> tauri::Result<()> {
    // The title bar must be reachable.
    let (x, y) = (place.x + place.width as i32 / 2, place.y + 16);
    let visible = window.available_monitors()?.iter().any(|m| {
        let (from, size) = (m.position(), m.size());
        (from.x..from.x + size.width as i32).contains(&x)
            && (from.y..from.y + size.height as i32).contains(&y)
    });
    if visible {
        window.set_position(PhysicalPosition::new(place.x, place.y))?;
        window.set_size(PhysicalSize::new(place.width, place.height))?;
    }
    if place.maximized {
        window.maximize()?;
    }
    Ok(())
}
