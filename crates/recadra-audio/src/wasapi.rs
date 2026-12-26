//! Pieces shared by capture and playback.

use recadra_core::{Error, ErrorKind, Result};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{
    SPEAKER_BACK_LEFT, SPEAKER_BACK_RIGHT, SPEAKER_FRONT_CENTER, SPEAKER_FRONT_LEFT,
    SPEAKER_FRONT_RIGHT, SPEAKER_LOW_FREQUENCY, SPEAKER_SIDE_LEFT, SPEAKER_SIDE_RIGHT,
    WAVE_FORMAT_EXTENSIBLE,
};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::SAMPLE_RATE;

/// An event that Windows signals when a device needs attention.
pub struct Event(HANDLE);

impl Event {
    pub fn new() -> Result<Self> {
        // SAFETY: creates an unnamed event that resets itself.
        Ok(Self(unsafe { CreateEventW(None, false, false, None) }?))
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }

    /// Returns false when nothing happened within `ms`.
    pub fn wait(&self, ms: u32) -> bool {
        // SAFETY: valid handle.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Flags that let Windows convert between our format and that of the device.
pub const CONVERT: u32 =
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

const STEREO: u32 = SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT;
const SURROUND_51: u32 =
    STEREO | SPEAKER_FRONT_CENTER | SPEAKER_LOW_FREQUENCY | SPEAKER_BACK_LEFT | SPEAKER_BACK_RIGHT;

/// 32-bit float at the internal sample rate.
pub fn float_format(channels: usize) -> WAVEFORMATEXTENSIBLE {
    let block = channels as u16 * 4;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels as u16,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * block as u32,
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: match channels {
            1 => SPEAKER_FRONT_CENTER,
            6 => SURROUND_51,
            8 => SURROUND_51 | SPEAKER_SIDE_LEFT | SPEAKER_SIDE_RIGHT,
            _ => STEREO,
        },
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

/// Describes the format that a device uses internally.
pub fn native_format(client: &IAudioClient) -> String {
    // SAFETY: Windows returns a valid structure that we free. Fields are copied because
    // the structure is packed.
    unsafe {
        let Ok(format) = client.GetMixFormat() else {
            return "unknown".into();
        };
        let WAVEFORMATEX {
            nSamplesPerSec,
            nChannels,
            wBitsPerSample,
            wFormatTag,
            ..
        } = *format;
        let float = match wFormatTag as u32 {
            WAVE_FORMAT_IEEE_FLOAT => true,
            WAVE_FORMAT_EXTENSIBLE => {
                let sub = (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat;
                sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            }
            _ => false,
        };
        CoTaskMemFree(Some(format.cast()));
        let kind = if float { "float" } else { "integer" };
        format!("{nSamplesPerSec} Hz, {nChannels} channels, {wBitsPerSample}-bit {kind}")
    }
}

/// Turns common device errors into helpful messages.
pub fn explain(error: windows::core::Error) -> Error {
    let code = error.code();
    let (kind, message) =
        if code == AUDCLNT_E_DEVICE_INVALIDATED || code == AUDCLNT_E_RESOURCES_INVALIDATED {
            (
                ErrorKind::DeviceLost,
                "The audio device was disconnected or its settings changed.",
            )
        } else if code == AUDCLNT_E_DEVICE_IN_USE || code == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
            (
                ErrorKind::DeviceBusy,
                "Another program uses this audio device exclusively.",
            )
        } else if code == E_ACCESSDENIED {
            (
                ErrorKind::PermissionDenied,
                "Windows blocks access to the microphone. Allow it for desktop apps in Settings > \
             Privacy & security > Microphone.",
            )
        } else if code == AUDCLNT_E_UNSUPPORTED_FORMAT {
            (
                ErrorKind::Unsupported,
                "The audio device does not support the required format.",
            )
        } else if code == AUDCLNT_E_SERVICE_NOT_RUNNING {
            (
                ErrorKind::Backend,
                "The Windows audio service is not running.",
            )
        } else {
            (ErrorKind::Backend, "The audio device reported an error.")
        };
    Error::new(kind, message).with_detail(error.to_string())
}
