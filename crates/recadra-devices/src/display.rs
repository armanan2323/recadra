//! Monitors.

use std::collections::HashMap;

use recadra_core::{Error, Result};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, PCWSTR};

/// A connected monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DisplayInfo {
    /// Device path. The same monitor on the same port keeps it across restarts.
    pub id: String,
    /// Name shown to the user, such as "DELL U2720Q".
    pub name: String,
    /// Position on the desktop in physical pixels.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f32,
    /// 1.0 is 100 percent.
    pub scale: f32,
    pub primary: bool,
    /// Windows handle of the monitor. Only valid until displays change.
    #[serde(skip)]
    #[ts(skip)]
    pub handle: isize,
}

/// Makes Windows report physical pixels to the current thread, whatever the
/// process default is.
pub(crate) struct PhysicalPixels(DPI_AWARENESS_CONTEXT);

impl PhysicalPixels {
    pub fn new() -> Self {
        // SAFETY: constant context value. The previous one is restored on drop.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the value came from the same function.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

pub(crate) fn wide_text(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

struct Target {
    path: String,
    name: String,
    refresh_hz: f32,
}

/// Connections between graphics cards and displays, and the modes that they refer to. Empty
/// if Windows does not know them, for example in a remote session.
fn connections() -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    let flags = QDC_ONLY_ACTIVE_PATHS;
    // SAFETY: both counters are writable.
    if unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) }
        != ERROR_SUCCESS
    {
        return Default::default();
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the arrays have the lengths that are passed along.
    let ret = unsafe {
        QueryDisplayConfig(
            flags,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    // The arrangement can change between the calls. The next refresh picks it up.
    if ret != ERROR_SUCCESS {
        return Default::default();
    }
    paths.truncate(path_count as usize);
    modes.truncate(mode_count as usize);
    (paths, modes)
}

/// Names and refresh rates by GDI device name, such as `\\.\DISPLAY1`.
fn targets() -> HashMap<String, Target> {
    let mut found = HashMap::new();
    for path in connections().0 {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
        target.header.adapterId = path.targetInfo.adapterId;
        target.header.id = path.targetInfo.id;
        // SAFETY: each header is the first field of a structure of the stated size.
        let ok = unsafe {
            DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
        };
        if !ok {
            continue;
        }
        let rate = path.targetInfo.refreshRate;
        found.insert(
            wide_text(&source.viewGdiDeviceName),
            Target {
                path: wide_text(&target.monitorDevicePath),
                name: wide_text(&target.monitorFriendlyDeviceName),
                refresh_hz: rate.Numerator as f32 / rate.Denominator.max(1) as f32,
            },
        );
    }
    found
}

/// The graphics card that drives a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayCard {
    /// Number of the card, which is valid until Windows restarts. Direct3D uses the same one.
    pub luid: i64,
    /// The display is the primary one.
    pub primary: bool,
}

/// The cards that really drive the active displays, one entry for each display.
pub fn display_cards() -> Vec<DisplayCard> {
    let (paths, modes) = connections();
    paths
        .iter()
        .map(|path| {
            let luid = path.sourceInfo.adapterId;
            // SAFETY: without virtual modes, which were not asked for, this is always an index.
            let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
            let mode = modes
                .get(index)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE);
            DisplayCard {
                luid: (luid.HighPart as i64) << 32 | luid.LowPart as i64,
                // The primary display always has its corner at the origin.
                primary: mode.is_some_and(|m| {
                    // SAFETY: the type of the mode was checked above.
                    let at = unsafe { m.Anonymous.sourceMode.position };
                    at.x == 0 && at.y == 0
                }),
            }
        })
        .collect()
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector passed by `list_displays`, which outlives the
    // enumeration. The callback runs on the same thread.
    unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
    true.into()
}

/// All connected monitors, the primary one first.
pub fn list_displays() -> Result<Vec<DisplayInfo>> {
    let _dpi = PhysicalPixels::new();
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only runs during the call and receives a valid pointer.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&raw mut monitors as isize),
        )
    };
    if !ok.as_bool() {
        return Err(Error::internal(
            "Windows did not return the list of displays.",
        ));
    }
    let targets = targets();
    let mut list: Vec<DisplayInfo> = Vec::new();
    for monitor in monitors {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the size field announces the extended structure.
        if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
            continue;
        }
        let gdi_name = wide_text(&info.szDevice);
        let rect = info.monitorInfo.rcMonitor;
        let (mut dpi_x, mut dpi_y) = (96, 96);
        // SAFETY: valid monitor and writable outputs. On failure 100 percent stays.
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        let target = targets.get(&gdi_name);
        let number = gdi_name
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .to_owned();
        let name = match target.map(|t| t.name.trim()).filter(|n| !n.is_empty()) {
            Some(name) => name.to_owned(),
            // Built-in panels usually report no name.
            None => format!("Display {number}"),
        };
        list.push(DisplayInfo {
            id: target
                .map(|t| t.path.clone())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| gdi_name.clone()),
            name,
            x: rect.left,
            y: rect.top,
            width: (rect.right - rect.left).max(0) as u32,
            height: (rect.bottom - rect.top).max(0) as u32,
            refresh_hz: target.map_or_else(|| current_refresh(&info.szDevice), |t| t.refresh_hz),
            scale: dpi_x as f32 / 96.0,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            handle: monitor.0 as isize,
        });
    }
    list.sort_by_key(|d| (!d.primary, d.x, d.y));
    Ok(list)
}

fn current_refresh(device: &[u16; 32]) -> f32 {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: the name is terminated and `mode` carries its size.
    let ok =
        unsafe { EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) };
    if ok.as_bool() {
        mode.dmDisplayFrequency as f32
    } else {
        60.0
    }
}

/// Finds a monitor by id. An empty id means the primary monitor.
pub fn find_display(id: &str) -> Result<DisplayInfo> {
    let list = list_displays()?;
    let found = if id.is_empty() {
        list.into_iter().find(|d| d.primary)
    } else {
        list.into_iter().find(|d| d.id == id)
    };
    found.ok_or_else(|| Error::not_found("The display is not connected."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stop_at_the_terminator() {
        assert_eq!(wide_text(&[65, 66, 0, 67]), "AB");
        assert_eq!(wide_text(&[65, 66]), "AB");
    }

    #[test]
    #[ignore = "hardware: needs a connected display"]
    fn the_primary_display_is_listed_first() {
        let list = list_displays().unwrap();
        println!("{list:#?}");
        assert!(list[0].primary && list[0].width > 0 && list[0].refresh_hz > 1.0);
        assert_eq!(find_display("").unwrap(), list[0]);
        assert_eq!(find_display(&list[0].id).unwrap(), list[0]);
        assert!(find_display("missing").is_err());
        let cards = display_cards();
        println!("{cards:?}");
        assert_eq!(cards.iter().filter(|c| c.primary).count(), 1);
    }
}
