//! Playback of monitored sources.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use recadra_core::thread::MediaPriority;
use recadra_core::{InputStatus, Result, now};
use recadra_devices::audio::device_name;
use recadra_devices::{AudioFlow, init_com, open_audio_device};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::CLSCTX_ALL;

use crate::capture::{ActiveDevice, Shared};
use crate::timeline::{Reader, Timeline};
use crate::wasapi::{CONVERT, Event, explain, float_format, native_format};
use crate::{SAMPLE_RATE, silence};

/// Buffer of the playback device in units of 100 ns.
const BUFFER: i64 = 300_000;

/// Time between the mixer finishing a block and its latest use for playback.
const MARGIN_NS: i64 = 40_000_000;

/// Plays a timeline on a device until it is dropped.
pub struct MonitorOutput {
    timeline: Arc<Timeline>,
    shared: Arc<Shared>,
    delay_ns: Arc<AtomicI64>,
}

impl MonitorOutput {
    pub fn open(device: Option<String>, channels: usize) -> Self {
        let timeline = Arc::new(Timeline::new(channels));
        let shared = Arc::new(Shared::default());
        let delay_ns = Arc::new(AtomicI64::new(0));
        let (source, state, delay) = (timeline.clone(), shared.clone(), delay_ns.clone());
        let spawned = std::thread::Builder::new()
            .name("audio monitor".into())
            .spawn(move || {
                init_com();
                let _priority = MediaPriority::audio();
                let _watcher = state.watch(AudioFlow::Output, device.is_none());
                let name = device.as_deref().unwrap_or("default").to_owned();
                state.supervise(&name, || play(device.as_deref(), &source, &state, &delay));
            });
        if let Err(e) = spawned {
            shared.set(InputStatus::Failed {
                reason: e.to_string(),
            });
        }
        Self {
            timeline,
            shared,
            delay_ns,
        }
    }

    pub fn timeline(&self) -> &Arc<Timeline> {
        &self.timeline
    }

    /// Tells how far the mixer works in the past.
    pub fn set_mixer_latency(&self, ns: i64) {
        self.delay_ns.store(ns + MARGIN_NS, Ordering::Relaxed);
    }

    pub fn status(&self) -> InputStatus {
        self.shared.status.lock().clone()
    }

    pub fn device(&self) -> Option<ActiveDevice> {
        self.shared.device.lock().clone()
    }
}

impl Drop for MonitorOutput {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

fn play(
    device_id: Option<&str>,
    timeline: &Timeline,
    shared: &Shared,
    delay: &AtomicI64,
) -> Result<()> {
    let (device, id) = open_audio_device(AudioFlow::Output, device_id)?;
    let channels = timeline.channels();
    // SAFETY: valid interfaces throughout. Each buffer is only written between GetBuffer
    // and ReleaseBuffer and has the requested number of frames.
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
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK | CONVERT,
                BUFFER,
                0,
                &format.Format,
                None,
            )
            .map_err(explain)?;
        let event = Event::new()?;
        client.SetEventHandle(event.raw()).map_err(explain)?;
        let size = client.GetBufferSize().map_err(explain)?;
        let render: IAudioRenderClient = client.GetService().map_err(explain)?;
        client.Start().map_err(explain)?;
        shared.set(InputStatus::Live);
        let mut reader = Reader::default();
        while !shared.stopping() && !shared.reopen.load(Ordering::Acquire) {
            event.wait(100);
            let waiting = client.GetCurrentPadding().map_err(explain)?;
            let free = size.saturating_sub(waiting);
            if free == 0 {
                continue;
            }
            // The new samples are heard after those that are already waiting.
            let heard = now().offset_ns(waiting as i64 * 1_000_000_000 / SAMPLE_RATE as i64);
            let mut planes = silence(channels, free as usize);
            reader.read(
                timeline,
                heard.offset_ns(-delay.load(Ordering::Relaxed)),
                &mut planes,
            );
            let data = render.GetBuffer(free).map_err(explain)?;
            let out = std::slice::from_raw_parts_mut(data.cast::<f32>(), free as usize * channels);
            for (i, value) in out.iter_mut().enumerate() {
                *value = planes[i % channels][i / channels].clamp(-1.0, 1.0);
            }
            render.ReleaseBuffer(free, 0).map_err(explain)?;
        }
        let _ = client.Stop();
    }
    Ok(())
}
