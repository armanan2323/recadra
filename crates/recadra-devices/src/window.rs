//! Application windows that can be captured.

use recadra_core::{Error, Result, Size};
use recadra_scenes::{WindowMatch, WindowTarget};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

use crate::display::{PhysicalPixels, wide_text};

/// A window that is currently open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WindowInfo {
    pub target: WindowTarget,
    pub size: Size,
    pub minimized: bool,
    /// True when the window covers its whole monitor.
    pub fullscreen: bool,
    #[serde(skip)]
    #[ts(skip)]
    pub handle: isize,
}

/// Windows of the desktop shell. They are always present and never useful.
const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
];

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector passed by `list_windows`, which outlives the
    // enumeration. The callback runs on the same thread.
    unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
    true.into()
}

fn window_text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer length is passed along. Works for windows that vanished.
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: as in `window_text`.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is writable.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// File name of the program that owns a process id.
fn program_name(pid: u32) -> Option<String> {
    // SAFETY: the handle is closed below. The buffer length is passed along.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let ret = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        ret.ok()?;
        let path = wide_text(&buffer);
        path.rsplit('\\').next().map(str::to_owned)
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the attribute is a 32-bit value and the size matches.
    let ret = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    ret.is_ok() && cloaked != 0
}

/// Outline of the visible window, without the invisible resize borders.
fn frame_bounds(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: the attribute is a RECT and the size matches. Both calls only write
    // to `rect`.
    unsafe {
        let ret = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        );
        if ret.is_err() {
            let _ = GetWindowRect(hwnd, &mut rect);
        }
    }
    rect
}

fn covers_monitor(hwnd: HWND, frame: &RECT) -> bool {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure carries its size.
    let ok =
        unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) };
    let m = info.rcMonitor;
    ok.as_bool()
        && frame.left <= m.left
        && frame.top <= m.top
        && frame.right >= m.right
        && frame.bottom >= m.bottom
}

/// Describes a window if it is one that can be captured.
fn describe(hwnd: HWND) -> Option<WindowInfo> {
    // SAFETY: these calls accept any handle, including windows that vanished.
    let (visible, minimized, ex_style) = unsafe {
        (
            IsWindowVisible(hwnd).as_bool(),
            IsIconic(hwnd).as_bool(),
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        )
    };
    if !visible || ex_style & WS_EX_TOOLWINDOW.0 != 0 || is_cloaked(hwnd) {
        return None;
    }
    let pid = process_id(hwnd);
    // Capturing the application's own window would show the preview in the preview.
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let title = window_text(hwnd);
    let class = class_name(hwnd);
    if title.trim().is_empty() || SHELL_CLASSES.contains(&class.as_str()) {
        return None;
    }
    let frame = frame_bounds(hwnd);
    let size = Size::new(
        (frame.right - frame.left).max(0) as u32,
        (frame.bottom - frame.top).max(0) as u32,
    );
    if size.is_empty() {
        return None;
    }
    Some(WindowInfo {
        target: WindowTarget {
            title,
            class,
            exe: program_name(pid).unwrap_or_default(),
        },
        size,
        minimized,
        fullscreen: !minimized && covers_monitor(hwnd, &frame),
        handle: hwnd.0 as isize,
    })
}

/// Open windows in front-to-back order.
pub fn list_windows() -> Result<Vec<WindowInfo>> {
    let _dpi = PhysicalPixels::new();
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during the call and receives a valid pointer.
    unsafe { EnumWindows(Some(collect), LPARAM(&raw mut handles as isize)) }?;
    Ok(handles.into_iter().filter_map(describe).collect())
}

/// Picks the window that best fits a saved target.
fn best_match<'a>(
    windows: &'a [WindowInfo],
    target: &WindowTarget,
    matching: WindowMatch,
) -> Option<&'a WindowInfo> {
    let same_program = |w: &&WindowInfo| w.target.exe.eq_ignore_ascii_case(&target.exe);
    windows
        .iter()
        .filter(same_program)
        .filter(|w| match matching {
            WindowMatch::Program => true,
            WindowMatch::Title => w.target.title == target.title,
            WindowMatch::WindowType => w.target.class == target.class,
        })
        // The list is ordered front to back and `min_by_key` keeps the first of
        // equals, so the frontmost window wins a tie.
        .min_by_key(|w| {
            (
                w.target.title != target.title,
                w.target.class != target.class,
            )
        })
}

/// Finds an open window that fits a saved target.
pub fn find_window(target: &WindowTarget, matching: WindowMatch) -> Result<WindowInfo> {
    let windows = list_windows()?;
    best_match(&windows, target, matching)
        .cloned()
        .ok_or_else(|| {
            let name = if target.title.is_empty() {
                &target.exe
            } else {
                &target.title
            };
            Error::not_found(format!("The window \"{name}\" is not open."))
        })
}

/// The window in front, if it fills a whole monitor.
pub fn fullscreen_window() -> Option<WindowInfo> {
    let _dpi = PhysicalPixels::new();
    // SAFETY: no preconditions. Returns null when no window has the focus.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        None
    } else {
        describe(hwnd).filter(|w| w.fullscreen)
    }
}

/// Current state of a window that was found earlier.
pub fn refresh_window(handle: isize) -> Option<WindowInfo> {
    let _dpi = PhysicalPixels::new();
    describe(HWND(handle as *mut _))
}

/// Area of the window's content relative to the captured picture, in pixels:
/// left, top, right, bottom to cut away.
pub fn client_insets(handle: isize) -> Option<[u32; 4]> {
    let _dpi = PhysicalPixels::new();
    let hwnd = HWND(handle as *mut _);
    let frame = frame_bounds(hwnd);
    let mut client = RECT::default();
    let mut origin = windows::Win32::Foundation::POINT::default();
    // SAFETY: both structures are writable. Fails for windows that vanished.
    unsafe {
        GetClientRect(hwnd, &mut client).ok()?;
        if !windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
    }
    let cut = |v: i32| v.max(0) as u32;
    Some([
        cut(origin.x - frame.left),
        cut(origin.y - frame.top),
        cut(frame.right - (origin.x + client.right)),
        cut(frame.bottom - (origin.y + client.bottom)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(title: &str, class: &str, exe: &str) -> WindowInfo {
        WindowInfo {
            target: WindowTarget {
                title: title.into(),
                class: class.into(),
                exe: exe.into(),
            },
            size: Size::new(10, 10),
            minimized: false,
            fullscreen: false,
            handle: 0,
        }
    }

    #[test]
    fn matching_prefers_the_same_title_but_accepts_changes() {
        let open = [
            window("Inbox", "Main", "mail.exe"),
            window("doc2 - Editor", "Main", "editor.exe"),
            window("doc1 - Editor", "Main", "Editor.exe"),
            window("Find", "Dialog", "editor.exe"),
        ];
        let target = WindowTarget {
            title: "doc1 - Editor".into(),
            class: "Main".into(),
            exe: "editor.exe".into(),
        };
        let title = |t: &WindowTarget, m| best_match(&open, t, m).map(|w| w.target.title.as_str());
        assert_eq!(title(&target, WindowMatch::Program), Some("doc1 - Editor"));

        // The document was closed. Another window of the program takes over.
        let gone = WindowTarget {
            title: "doc9 - Editor".into(),
            ..target.clone()
        };
        assert_eq!(title(&gone, WindowMatch::Program), Some("doc2 - Editor"));
        assert_eq!(title(&gone, WindowMatch::Title), None);
        assert_eq!(title(&gone, WindowMatch::WindowType), Some("doc2 - Editor"));

        let other = WindowTarget {
            exe: "missing.exe".into(),
            ..target
        };
        assert_eq!(title(&other, WindowMatch::Program), None);
    }

    #[test]
    fn vanished_windows_are_handled() {
        assert!(refresh_window(0x7FFF_FFF0).is_none());
        assert!(client_insets(0x7FFF_FFF0).is_none());
    }

    #[test]
    #[ignore = "hardware: needs an interactive desktop"]
    fn open_windows_are_listed() {
        let list = list_windows().unwrap();
        // Titles are private, so only their number is printed.
        println!("{} windows", list.len());
        assert!(
            list.iter()
                .all(|w| !w.target.exe.is_empty() || w.size.width > 0)
        );
    }
}
