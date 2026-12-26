//! Audio endpoints.

use std::sync::Arc;

use recadra_core::{Context, Result};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{HSTRING, PCWSTR, PWSTR, implement};

use crate::com::init_com;

/// Direction of an audio device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AudioFlow {
    /// Microphones and line inputs.
    Input,
    /// Speakers and headphones. Their output can be captured as desktop audio.
    Output,
}

impl AudioFlow {
    fn raw(self) -> EDataFlow {
        match self {
            Self::Input => eCapture,
            Self::Output => eRender,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub flow: AudioFlow,
    pub is_default: bool,
}

pub(crate) fn take_string(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: callers pass strings that Windows allocated for them.
    unsafe {
        let value = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        value
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised by the callers.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .context("The Windows audio service is not available.")
}

fn device_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: valid interface. The returned string is owned by the caller.
    unsafe { device.GetId() }.ok().and_then(take_string)
}

/// Name of a device as shown in the Windows settings.
pub fn device_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: valid interfaces. The value converts itself and is freed on drop.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = value.to_string();
        (!name.is_empty()).then_some(name)
    }
}

/// Active devices of one direction, the default device first.
pub fn list_audio_devices(flow: AudioFlow) -> Result<Vec<AudioDeviceInfo>> {
    init_com();
    let enumerator = enumerator()?;
    // SAFETY: valid interfaces throughout.
    unsafe {
        let default = enumerator
            .GetDefaultAudioEndpoint(flow.raw(), eConsole)
            .ok()
            .as_ref()
            .and_then(device_id);
        let collection = enumerator
            .EnumAudioEndpoints(flow.raw(), DEVICE_STATE_ACTIVE)
            .context("The audio devices could not be listed.")?;
        let mut list = Vec::new();
        for index in 0..collection.GetCount()? {
            // A device can disappear while the list is read.
            let Ok(device) = collection.Item(index) else {
                continue;
            };
            let Some(id) = device_id(&device) else {
                continue;
            };
            list.push(AudioDeviceInfo {
                name: device_name(&device).unwrap_or_else(|| "Audio device".into()),
                flow,
                is_default: default.as_deref() == Some(&id),
                id,
            });
        }
        list.sort_by_key(|d| (!d.is_default, d.name.to_lowercase()));
        Ok(list)
    }
}

/// Opens an endpoint. `None` follows the Windows default device.
///
/// The calling thread must have COM initialised.
pub fn open_audio_device(flow: AudioFlow, id: Option<&str>) -> Result<(IMMDevice, String)> {
    let enumerator = enumerator()?;
    // SAFETY: valid interface and terminated string.
    let device = unsafe {
        match id {
            Some(id) => enumerator.GetDevice(&HSTRING::from(id)),
            None => enumerator.GetDefaultAudioEndpoint(flow.raw(), eConsole),
        }
    }
    .context(match (flow, id) {
        (_, Some(_)) => "The audio device is not connected.",
        (AudioFlow::Input, None) => "No microphone is connected.",
        (AudioFlow::Output, None) => "No speakers or headphones are connected.",
    })?;
    // SAFETY: valid interface.
    if unsafe { device.GetState() }? != DEVICE_STATE_ACTIVE {
        return Err(recadra_core::Error::not_found(
            "The audio device is unplugged or disabled.",
        ));
    }
    let id = device_id(&device).unwrap_or_default();
    Ok((device, id))
}

/// Something about the audio devices changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioDeviceEvent {
    /// Windows switched to another default device.
    DefaultChanged(AudioFlow),
    /// A device was connected, removed, enabled or disabled.
    ListChanged,
}

type Callback = dyn Fn(AudioDeviceEvent) + Send + Sync;

#[implement(IMMNotificationClient)]
struct Listener {
    callback: Arc<Callback>,
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        (self.callback)(AudioDeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        (self.callback)(AudioDeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        (self.callback)(AudioDeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        // Windows reports each role separately. One event is enough.
        if role == eConsole {
            let flow = if flow == eCapture {
                AudioFlow::Input
            } else {
                AudioFlow::Output
            };
            (self.callback)(AudioDeviceEvent::DefaultChanged(flow));
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Reports device changes until it is dropped.
///
/// The callback runs on a thread owned by Windows and must return quickly.
pub struct AudioDeviceWatcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

// SAFETY: the device enumerator is registered as free-threaded ("Both"), and the
// listener only holds a `Send + Sync` callback.
unsafe impl Send for AudioDeviceWatcher {}
// SAFETY: as above.
unsafe impl Sync for AudioDeviceWatcher {}

impl AudioDeviceWatcher {
    pub fn new(callback: impl Fn(AudioDeviceEvent) + Send + Sync + 'static) -> Result<Self> {
        init_com();
        let enumerator = enumerator()?;
        let client: IMMNotificationClient = Listener {
            callback: Arc::new(callback),
        }
        .into();
        // SAFETY: the client stays alive until it is unregistered in `drop`.
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }?;
        Ok(Self { enumerator, client })
    }
}

impl Drop for AudioDeviceWatcher {
    fn drop(&mut self) {
        // SAFETY: unregisters the client that was registered in `new`.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_device_is_reported() {
        init_com();
        assert!(open_audio_device(AudioFlow::Output, Some("missing")).is_err());
    }

    #[test]
    #[ignore = "hardware: needs audio devices"]
    fn devices_are_listed_with_the_default_first() {
        for flow in [AudioFlow::Input, AudioFlow::Output] {
            let list = list_audio_devices(flow).unwrap();
            println!("{list:#?}");
            assert!(list[0].is_default && !list[0].name.is_empty());
        }
        let _watcher = AudioDeviceWatcher::new(|_| {}).unwrap();
    }
}
