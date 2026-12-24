//! Graphics adapters and the shared Direct3D 11 device.

use rift_core::{Context, Error, ErrorKind, Result};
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

fn describe(index: u32, adapter: &IDXGIAdapter1) -> Result<AdapterInfo> {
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
        Ok(AdapterInfo {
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
        })
    }
}

fn enumerate() -> Result<Vec<(AdapterInfo, IDXGIAdapter1)>> {
    let factory = factory()?;
    let mut list = Vec::new();
    for index in 0.. {
        // SAFETY: the factory is valid. An error marks the end of the list.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        list.push((describe(index, &adapter)?, adapter));
    }
    Ok(list)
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
    /// GPUs this is usually the integrated one.
    pub fn open(preferred: Option<&str>) -> Result<Self> {
        let adapters = enumerate()?;
        let by_name =
            preferred.and_then(|name| adapters.iter().find(|(info, _)| info.name == name));
        if by_name.is_none()
            && let Some(name) = preferred
        {
            tracing::warn!(
                adapter = name,
                "preferred graphics adapter not found, using default"
            );
        }
        let mut order: Vec<&(AdapterInfo, IDXGIAdapter1)> = by_name.into_iter().collect();
        order.extend(
            adapters
                .iter()
                .filter(|(a, _)| a.drives_primary && !a.is_software),
        );
        order.extend(adapters.iter().filter(|(a, _)| !a.is_software));
        order.extend(adapters.iter().filter(|(a, _)| a.is_software));

        let mut last = None;
        for (info, adapter) in order {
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
        if std::env::var_os("RIFT_D3D_DEBUG").is_some() {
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
