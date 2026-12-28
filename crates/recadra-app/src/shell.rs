//! Explorer, the browser and the own window.

use std::ffi::OsStr;
use std::path::Path;

use recadra_core::{APP_NAME, Context, Error, Language, Result, Rgba, said};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::ShutdownBlockReasonCreate;
use windows::Win32::UI::Shell::{
    DefSubclassProc, SHOpenFolderAndSelectItems, SHParseDisplayName, SetWindowSubclass,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL, SetWindowDisplayAffinity,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_ENDSESSION, WM_QUERYENDSESSION,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const CANNOT_OPEN: &str = "Windows could not open the file.";

/// The file name for messages.
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

/// Shell functions need a thread of their own kind and can take a while.
fn on_shell_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            // SAFETY: balanced by `CoUninitialize` on the same thread if it succeeded.
            let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let result = work();
            if started {
                // SAFETY: see above.
                unsafe { CoUninitialize() };
            }
            result
        });
        thread
            .join()
            .unwrap_or_else(|_| Err(Error::internal("Explorer could not be opened.")))
    })
}

/// Opens something with the program that Windows has for it. Says what went wrong otherwise.
fn execute(target: impl AsRef<OsStr>, problem: &str) -> Result<()> {
    let target = HSTRING::from(target.as_ref());
    on_shell_thread(move || {
        // SAFETY: all strings are terminated and outlive the call.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &target,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // Larger values mean success.
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err(Error::new(recadra_core::ErrorKind::Backend, problem)
                .with_detail(format!("ShellExecute returned {}", result.0 as isize)))
        }
    })
}

fn require(path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    Err(Error::not_found(format!(
        "{} was moved or deleted.",
        file_name(path)
    )))
}

/// Opens a video with the default player.
pub(crate) fn open(path: &Path) -> Result<()> {
    // The path comes from a file. It must never start a program.
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    if !matches!(extension.as_deref(), Some("mkv" | "mp4" | "mov")) {
        return Err(Error::invalid("This is not a recording."));
    }
    require(path)?;
    execute(path, CANNOT_OPEN)
}

/// Opens a page in the browser of the user. Only for addresses that are part of the program,
/// so nothing that comes from a file or the interface can start anything here.
pub(crate) fn open_page(address: &'static str) -> Result<()> {
    execute(address, "Windows could not open the page in the browser.")
}

/// Opens a folder in Explorer and creates it if necessary.
pub(crate) fn open_folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).context("The folder does not exist.")?;
    if !path.is_dir() {
        return Err(Error::invalid("This is not a folder."));
    }
    execute(path, CANNOT_OPEN)
}

/// Shows a file in Explorer.
pub(crate) fn reveal(path: &Path) -> Result<()> {
    require(path)?;
    let file = HSTRING::from(path.as_os_str());
    on_shell_thread(move || {
        let mut item = std::ptr::null_mut();
        // SAFETY: the string is terminated. `item` receives a list that is freed once.
        unsafe {
            SHParseDisplayName(&file, None, &mut item, 0, None)?;
            let shown = SHOpenFolderAndSelectItems(item, None, 0);
            CoTaskMemFree(Some(item.cast()));
            shown.context("Explorer could not be opened.")
        }
    })
}

/// Keeps the window out of captures of the display, or shows it there again.
pub(crate) fn hide_from_capture(window: isize, hide: bool) {
    let affinity = if hide {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: fails without harm if the window no longer exists.
    let result = unsafe { SetWindowDisplayAffinity(HWND(window as *mut _), affinity) };
    match result {
        Ok(()) => tracing::info!(hide, "own window in captures"),
        Err(e) => tracing::warn!(error = %e, hide, "the window cannot be hidden from captures"),
    }
}

/// Colors the title bar. Does nothing before Windows 11.
pub(crate) fn color_title_bar(window: isize, background: Rgba, text: Rgba) {
    let set = |attribute: DWMWINDOWATTRIBUTE, c: Rgba| {
        let color = COLORREF(u32::from_le_bytes([c.r, c.g, c.b, 0]));
        // SAFETY: the value has the announced size. Fails without harm on older versions.
        let _ = unsafe {
            DwmSetWindowAttribute(
                HWND(window as *mut _),
                attribute,
                (&raw const color).cast(),
                size_of::<COLORREF>() as u32,
            )
        };
    };
    set(DWMWA_CAPTION_COLOR, background);
    set(DWMWA_TEXT_COLOR, text);
}

/// Keeps the computer and its display on while the calling thread exists.
pub(crate) fn keep_awake(on: bool) {
    let required = if on {
        ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: no preconditions.
    if unsafe { SetThreadExecutionState(ES_CONTINUOUS | required) }.0 == 0 {
        tracing::warn!(on, "the power state cannot be changed");
    }
}

/// Calls `finish` when the user signs out or the computer shuts down. Windows waits for
/// it and shows the reason. Must be called on the thread of the window.
pub fn on_session_end(window: isize, finish: Box<dyn Fn()>) {
    /// Passed to `SetWindowSubclass`, which calls it on the thread of the window.
    unsafe extern "system" fn handle(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        finish: usize,
    ) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => {
                let reason = HSTRING::from(said("Recordings are being completed."));
                // SAFETY: `window` is valid during the call and belongs to this thread.
                let _ = unsafe { ShutdownBlockReasonCreate(window, &reason) };
                return LRESULT(1);
            }
            WM_ENDSESSION if wparam.0 != 0 => {
                tracing::info!("Windows is ending the session");
                // SAFETY: the box was leaked below and is only used on this thread.
                unsafe { (*(finish as *const Box<dyn Fn()>))() };
                return LRESULT(0);
            }
            _ => {}
        }
        // SAFETY: passes the message on unchanged.
        unsafe { DefSubclassProc(window, message, wparam, lparam) }
    }
    // One small box for each window, so nothing has to be freed.
    let data = Box::into_raw(Box::new(finish)) as usize;
    // SAFETY: `handle` has the required signature and `data` stays valid.
    if !unsafe { SetWindowSubclass(HWND(window as *mut _), Some(handle), 1, data) }.as_bool() {
        tracing::warn!("the end of the session will not be noticed");
    }
}

/// The first language in the list of Windows that the program speaks.
pub fn windows_language() -> Language {
    let read = |names: Option<PWSTR>, size: &mut u32| {
        let mut count = 0;
        // SAFETY: `size` is the length of the buffer. Without one, it receives the length.
        unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names, size) }
    };
    let mut size = 0;
    let _ = read(None, &mut size);
    let mut names = vec![0; size as usize];
    if let Err(e) = read(Some(PWSTR(names.as_mut_ptr())), &mut size) {
        tracing::warn!(error = %e, "the language of Windows is not known");
    }
    let names = String::from_utf16_lossy(&names);
    let known = |name: &str| match name.split('-').next() {
        Some("en") => Some(Language::En),
        Some("ru") => Some(Language::Ru),
        _ => None,
    };
    names.split('\0').find_map(known).unwrap_or_default()
}

/// Shows an error in a window of its own, for problems before the main window exists.
pub fn show_error(error: &Error) {
    let detail = error.detail.as_deref().map(recadra_diagnostics::redact);
    let detail = detail.map_or_else(String::new, |d| format!("\n\n{d}"));
    let text = HSTRING::from(format!("{}{detail}", said(&error.message)));
    let style = MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: both strings are terminated and outlive the call.
    unsafe { MessageBoxW(None, &text, &HSTRING::from(APP_NAME), style) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use recadra_core::ErrorKind;

    #[test]
    fn only_existing_videos_are_opened() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("tool.exe");
        std::fs::write(&program, "").unwrap();
        assert_eq!(open(&program).unwrap_err().kind, ErrorKind::InvalidInput);
        let missing = dir.path().join("gone.mkv");
        assert_eq!(open(&missing).unwrap_err().kind, ErrorKind::NotFound);
        let error = reveal(&missing).unwrap_err();
        assert_eq!(error.message, "gone.mkv was moved or deleted.");
    }
}
