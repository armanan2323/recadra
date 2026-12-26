//! Recording from microphones and from what speakers play.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use recadra_core::thread::MediaPriority;
use recadra_core::{InputStatus, Result, Timestamp};
use recadra_devices::audio::device_name;
use recadra_devices::{
    AudioDeviceEvent, AudioDeviceWatcher, AudioFlow, init_com, open_audio_device,
};
use serde::Serialize;
use ts_rs::TS;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::CLSCTX_ALL;

use crate::timeline::Timeline;
use crate::wasapi::{CONVERT, Event, explain, float_format, native_format};

/// The device that is really in use, which matters when a source follows the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ActiveDevice {
    pub id: String,
    pub name: String,
    /// Format of the device before conversion.
    pub format: String,
}

#[derive(Default)]
pub(crate) struct Shared {
    pub stop: AtomicBool,
    /// The device should be opened again.
    pub reopen: AtomicBool,
    pub status: Mutex<InputStatus>,
    pub device: Mutex<Option<ActiveDevice>>,
}

impl Shared {
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn set(&self, status: InputStatus) {
        *self.status.lock() = status;
    }

    /// Runs `stream` until the owner stops it. After errors and device changes the
    /// device is opened again.
    pub fn supervise(&self, what: &str, mut stream: impl FnMut() -> Result<()>) {
        while !self.stopping() {
            self.reopen.store(false, Ordering::Release);
            let Err(e) = stream() else { continue };
            *self.device.lock() = None;
            tracing::warn!(device = what, error = %e.log_line(), "audio device is not available");
            self.set(InputStatus::Failed { reason: e.message });
            // Tries again when a device changes, or after two seconds.
            for _ in 0..40 {
                if self.stopping() || self.reopen.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// Requests a new start when Windows switches the default device, or when the list
    /// changes while the device is missing.
    pub fn watch(
        self: &Arc<Self>,
        flow: AudioFlow,
        follows_default: bool,
    ) -> Option<AudioDeviceWatcher> {
        let shared = self.clone();
        AudioDeviceWatcher::new(move |event| {
            let relevant = match event {
                AudioDeviceEvent::DefaultChanged(changed) => follows_default && changed == flow,
                AudioDeviceEvent::ListChanged => shared.device.lock().is_none(),
            };
            if relevant {
                shared.reopen.store(true, Ordering::Release);
            }
        })
        .inspect_err(|e| tracing::warn!(error = %e.log_line(), "device changes go unnoticed"))
        .ok()
    }
}

/// Captures one device on its own thread until it is dropped.
pub struct DeviceCapture {
    timeline: Arc<Timeline>,
    shared: Arc<Shared>,
}

impl DeviceCapture {
    /// Starts capturing. `device` is `None` for the Windows default device. Output
    /// devices deliver what they play.
    pub fn open(flow: AudioFlow, device: Option<String>, channels: usize) -> Self {
        let timeline = Arc::new(Timeline::new(channels));
        let shared = Arc::new(Shared::default());
        let (target, state) = (timeline.clone(), shared.clone());
        let spawned = std::thread::Builder::new()
            .name("audio capture".into())
            .spawn(move || {
                init_com();
                let _priority = MediaPriority::audio();
                let _watcher = state.watch(flow, device.is_none());
                let name = device.as_deref().unwrap_or("default").to_owned();
                state.supervise(&name, || stream(flow, device.as_deref(), &target, &state));
            });
        if let Err(e) = spawned {
            shared.set(InputStatus::Failed {
                reason: e.to_string(),
            });
        }
        Self { timeline, shared }
    }

    pub fn timeline(&self) -> &Arc<Timeline> {
        &self.timeline
    }

    pub fn status(&self) -> InputStatus {
        self.shared.status.lock().clone()
    }

    pub fn device(&self) -> Option<ActiveDevice> {
        self.shared.device.lock().clone()
    }
}

impl Drop for DeviceCapture {
    fn drop(&mut self) {
        // The thread ends within 100 ms. Nobody has to wait for it.
        self.shared.stop.store(true, Ordering::Release);
    }
}

fn stream(
    flow: AudioFlow,
    device_id: Option<&str>,
    timeline: &Timeline,
    shared: &Shared,
) -> Result<()> {
    let (device, id) = open_audio_device(flow, device_id)?;
    // Microphones have one or two useful channels. Desktop sound can have more.
    let channels = match flow {
        AudioFlow::Input => timeline.channels().min(2),
        AudioFlow::Output => timeline.channels(),
    };
    let loopback = if flow == AudioFlow::Output {
        AUDCLNT_STREAMFLAGS_LOOPBACK
    } else {
        0
    };
    // SAFETY: valid interfaces throughout. Each buffer is only read between GetBuffer and
    // ReleaseBuffer and has the reported number of frames.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(explain)?;
        *shared.device.lock() = Some(ActiveDevice {
            id,
            name: device_name(&device).unwrap_or_else(|| "Audio device".into()),
            format: native_format(&client),
        });
        let format = float_format(channels);
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK | loopback | CONVERT,
                2_000_000,
                0,
                &format.Format,
                None,
            )
            .map_err(explain)?;
        let event = Event::new()?;
        client.SetEventHandle(event.raw()).map_err(explain)?;
        let capture: IAudioCaptureClient = client.GetService().map_err(explain)?;
        client.Start().map_err(explain)?;
        if flow == AudioFlow::Output {
            // Devices that play nothing deliver nothing, which is normal.
            shared.set(InputStatus::Live);
        }
        let mut live = false;
        while !shared.stopping() && !shared.reopen.load(Ordering::Acquire) {
            event.wait(100);
            while capture.GetNextPacketSize().map_err(explain)? > 0 {
                let (mut data, mut frames, mut flags, mut time) =
                    (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))
                    .map_err(explain)?;
                let unknown = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
                let time = (!unknown).then(|| Timestamp::from_100ns(time as i64));
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                if silent {
                    timeline.push(time, frames as usize, |_, _| 0.0);
                } else {
                    let samples =
                        std::slice::from_raw_parts(data.cast::<f32>(), frames as usize * channels);
                    timeline.push(time, frames as usize, |channel, i| {
                        if channel < channels {
                            samples[i * channels + channel]
                        } else {
                            0.0
                        }
                    });
                }
                capture.ReleaseBuffer(frames).map_err(explain)?;
                if !live {
                    live = true;
                    shared.set(InputStatus::Live);
                }
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}
