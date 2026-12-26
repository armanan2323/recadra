//! Graphics adapters and the shared Direct3D 11 device.

use recadra_core::{Context, Error, ErrorKind, Result};
use recadra_devices::{DisplayCard, display_cards};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GpuVendor {
    Nvidia,
    Intel,
    Amd,
    Microsoft,
    Other,
}

impl GpuVendor {
    fn from_pci_id(id: u32) -> Self {
        match id {
            0x10DE => Self::Nvidia,
            0x8086 => Self::Intel,
            0x1002 | 0x1022 => Self::Amd,
            0x1414 => Self::Microsoft,
            _ => Self::Other,
        }
    }
}

/// A graphics adapter as shown in the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdapterInfo {
    /// Stable for the running session. Not stored in profiles.
    pub index: u32,
    pub name: String,
    pub vendor: GpuVendor,
    pub dedicated_memory_mb: u32,
    /// Number of monitors connected to this adapter.
    pub outputs: u32,
    /// True when the primary monitor is connected to this adapter.
    pub drives_primary: bool,
    pub is_software: bool,
    /// Version of the graphics driver, empty if Windows does not report it.
    #[serde(default)]
    pub driver: String,
}

fn factory() -> Result<IDXGIFactory1> {
    // SAFETY: no preconditions.
    unsafe { CreateDXGIFactory1() }.context("Windows graphics services are not available.")
}

/// Returns the number of the card as well, which the settings of the displays use.
fn describe(index: u32, adapter: &IDXGIAdapter1) -> Result<(AdapterInfo, i64)> {
    // SAFETY: `adapter` is a valid interface. Enumeration stops at the first error.
    unsafe {
        let desc = adapter.GetDesc1()?;
        let len = desc
            .Description
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(desc.Description.len());
        let (mut outputs, mut drives_primary) = (0, false);
        while let Ok(output) = adapter.EnumOutputs(outputs) {
            outputs += 1;
            if let Ok(o) = output.GetDesc() {
                // The primary monitor always has its corner at the origin.
                let r = o.DesktopCoordinates;
                drives_primary |= o.AttachedToDesktop.as_bool() && r.left == 0 && r.top == 0;
            }
        }
        // Four numbers of 16 bits each.
        let driver = adapter
            .CheckInterfaceSupport(&IDXGIDevice::IID)
            .map_or_else(
                |_| String::new(),
                |v| {
                    [48, 32, 16, 0]
                        .map(|shift| ((v >> shift) & 0xFFFF).to_string())
                        .join(".")
                },
            );
        let luid = (desc.AdapterLuid.HighPart as i64) << 32 | desc.AdapterLuid.LowPart as i64;
        let info = AdapterInfo {
            index,
            name: String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_string(),
            vendor: GpuVendor::from_pci_id(desc.VendorId),
            dedicated_memory_mb: (desc.DedicatedVideoMemory / (1024 * 1024)) as u32,
            outputs,
            drives_primary,
            is_software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
            driver,
        };
        Ok((info, luid))
    }
}

/// Corrects which card the displays are connected to.
///
/// On notebooks with two graphics cards, the driver can make DXGI report all displays at the
/// card that it prefers for this program. The display settings of Windows always name the
/// card that drives them.
fn assign_displays(cards: &mut [(AdapterInfo, i64)], displays: &[DisplayCard]) {
    let known = |display: &DisplayCard| cards.iter().any(|(_, luid)| *luid == display.luid);
    // Displays over USB and in remote sessions belong to a card that cannot draw. DXGI then
    // names the one that draws for them.
    if !displays.iter().any(|d| d.primary && known(d)) {
        return;
    }
    for (info, luid) in cards {
        let own = || displays.iter().filter(|d| d.luid == *luid);
        info.outputs = own().count() as u32;
        info.drives_primary = own().any(|d| d.primary);
    }
}

/// Positions of the adapters in the order in which they are tried.
fn preference(adapters: &[AdapterInfo], wanted: Option<&str>) -> Vec<usize> {
    let mut order: Vec<_> = (0..adapters.len()).collect();
    order.sort_by_key(|i| {
        let a = &adapters[*i];
        (
            wanted != Some(a.name.as_str()),
            a.is_software,
            !a.drives_primary,
        )
    });
    order
}

fn enumerate() -> Result<Vec<(AdapterInfo, IDXGIAdapter1)>> {
    let factory = factory()?;
    let (mut cards, mut adapters) = (Vec::new(), Vec::new());
    for index in 0.. {
        // SAFETY: the factory is valid. An error marks the end of the list.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        cards.push(describe(index, &adapter)?);
        adapters.push(adapter);
    }
    assign_displays(&mut cards, &display_cards());
    let infos = cards.into_iter().map(|(info, _)| info);
    Ok(infos.zip(adapters).collect())
}

/// All adapters, including the software rasteriser.
pub fn list_adapters() -> Result<Vec<AdapterInfo>> {
    Ok(enumerate()?.into_iter().map(|(info, _)| info).collect())
}

/// The Direct3D 11 device used for capture, composition and preview.
///
/// Rendering happens on one thread. The device is multithread-protected because
/// Windows Graphics Capture and hardware encoders use it from their own threads.
#[derive(Clone)]
pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: AdapterInfo,
}

impl Gpu {
    /// Opens a device. `preferred` is an adapter name from the settings.
    ///
    /// Without a preference the adapter that drives the primary monitor is used:
    /// captured frames and the preview then stay on one GPU. On laptops with two
    /// GPUs this is usually the integrated one, and games have the other one for
    /// themselves.
    pub fn open(preferred: Option<&str>) -> Result<Self> {
        let adapters = enumerate()?;
        let infos: Vec<_> = adapters.iter().map(|(info, _)| info.clone()).collect();
        if let Some(name) = preferred
            && !infos.iter().any(|a| a.name == name)
        {
            tracing::warn!(
                adapter = name,
                "preferred graphics adapter not found, using default"
            );
        }
        let mut last = None;
        for index in preference(&infos, preferred) {
            let (info, adapter) = &adapters[index];
            match Self::create(info.clone(), adapter) {
                Ok(gpu) => {
                    tracing::info!(adapter = %info.name, "graphics device opened");
                    return Ok(gpu);
                }
                Err(e) => {
                    tracing::warn!(adapter = %info.name, error = %e.log_line(), "adapter rejected");
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| {
            Error::new(
                ErrorKind::Unsupported,
                "No graphics adapter with Direct3D 11 was found.",
            )
        }))
    }

    /// Opens the software device of Windows. It behaves the same on every computer,
    /// which makes it the reference for tests.
    pub fn open_software() -> Result<Self> {
        let (info, adapter) = enumerate()?
            .into_iter()
            .find(|(a, _)| a.is_software)
            .ok_or_else(|| Error::unsupported("The software graphics device is missing."))?;
        Self::create(info, &adapter)
    }

    fn create(info: AdapterInfo, adapter: &IDXGIAdapter1) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        if std::env::var_os("RECADRA_D3D_DEBUG").is_some() {
            flags |= D3D11_CREATE_DEVICE_DEBUG;
        }
        // SAFETY: all out-pointers are valid. With an explicit adapter the driver
        // type must be UNKNOWN, which it is.
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                flags,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context("The graphics device could not be opened.")?;
        let (Some(device), Some(context)) = (device, context) else {
            return Err(Error::internal("Direct3D returned no device."));
        };
        let protect: ID3D11Multithread = context.cast()?;
        // SAFETY: valid interface. The previous setting is not needed.
        let _ = unsafe { protect.SetMultithreadProtected(true) };
        Ok(Self {
            device,
            context,
            adapter: info,
        })
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    pub fn adapter(&self) -> &AdapterInfo {
        &self.adapter
    }

    /// The reason the device was lost, or `None` while it is working. Happens on
    /// driver updates, GPU resets and when an external GPU is unplugged.
    pub fn lost_reason(&self) -> Option<Error> {
        // SAFETY: valid interface.
        unsafe { self.device.GetDeviceRemovedReason() }
            .err()
            .map(|e| {
                let mut err = Error::from(e);
                err.kind = ErrorKind::DeviceLost;
                err
            })
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };
    use windows::core::PCWSTR;

    use super::*;

    /// A notebook as DXGI describes it when the driver prefers the fast card for a program,
    /// although the display is connected to the other one.
    fn notebook() -> Vec<(AdapterInfo, i64)> {
        [
            ("Fast", GpuVendor::Nvidia, 1),
            ("Integrated", GpuVendor::Intel, 0),
            ("Software", GpuVendor::Microsoft, 0),
        ]
        .into_iter()
        .zip(10..)
        .map(|((name, vendor, outputs), luid)| {
            let info = AdapterInfo {
                index: luid as u32 - 10,
                name: name.into(),
                vendor,
                dedicated_memory_mb: 0,
                outputs,
                drives_primary: outputs > 0,
                is_software: vendor == GpuVendor::Microsoft,
                driver: String::new(),
            };
            (info, luid)
        })
        .collect()
    }

    fn order(cards: &[(AdapterInfo, i64)], wanted: Option<&str>) -> Vec<String> {
        let infos: Vec<_> = cards.iter().map(|(info, _)| info.clone()).collect();
        let name = |i: usize| infos[i].name.clone();
        preference(&infos, wanted).into_iter().map(name).collect()
    }

    #[test]
    fn the_card_that_really_drives_the_main_display_is_automatic() {
        let mut cards = notebook();
        let display = |luid, primary| DisplayCard { luid, primary };
        assign_displays(&mut cards, &[display(10, false), display(11, true)]);
        let displays: Vec<_> = cards
            .iter()
            .map(|(a, _)| (a.outputs, a.drives_primary))
            .collect();
        assert_eq!(displays, [(1, false), (1, true), (0, false)]);
        assert_eq!(order(&cards, None), ["Integrated", "Fast", "Software"]);
        // The choice of the user has priority.
        let chosen = order(&cards, Some("Fast"));
        assert_eq!(chosen, ["Fast", "Integrated", "Software"]);
        assert_eq!(order(&cards, Some("Gone")), order(&cards, None));
    }

    #[test]
    fn dxgi_is_believed_when_windows_names_no_known_card() {
        // Displays over USB and in remote sessions belong to a card that cannot draw.
        let unknown = DisplayCard {
            luid: 99,
            primary: true,
        };
        for displays in [&[][..], &[unknown][..]] {
            let mut cards = notebook();
            assign_displays(&mut cards, displays);
            assert_eq!(cards, notebook());
            assert_eq!(order(&cards, None), ["Fast", "Integrated", "Software"]);
        }
    }

    /// Name of the card with the main display as GDI knows it.
    fn main_card() -> String {
        for index in 0.. {
            let mut device = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            // SAFETY: the structure is writable and carries its size.
            let more = unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) };
            assert!(more.as_bool(), "there is no main display");
            if device.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE) {
                let text = String::from_utf16_lossy(&device.DeviceString);
                return text.trim_end_matches('\0').to_owned();
            }
        }
        unreachable!()
    }

    #[test]
    #[ignore = "hardware: needs a graphics card with a display"]
    fn the_automatic_card_is_the_one_of_the_main_display() {
        let gpu = Gpu::open(None).unwrap();
        println!("{:#?}", list_adapters().unwrap());
        assert_eq!(gpu.adapter().name, main_card());
    }
}
