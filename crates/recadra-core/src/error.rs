//! The error type used across the workspace.
//!
//! Errors carry a machine-readable [`ErrorKind`], a message written for the
//! person using the app, and optional technical detail for logs.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Broad category of a failure. The UI uses it to choose an action to offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ErrorKind {
    InvalidInput,
    NotFound,
    AlreadyExists,
    InvalidState,
    PermissionDenied,
    DeviceLost,
    DeviceBusy,
    Unsupported,
    Io,
    DiskFull,
    Network,
    Encoder,
    Decoder,
    Backend,
    Timeout,
    Cancelled,
    Internal,
}

/// An error with a message suitable for showing to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, thiserror::Error)]
#[error("{message}")]
#[ts(export, rename = "RecadraError")]
pub struct Error {
    pub kind: ErrorKind,
    /// What went wrong and what to do about it, in plain language.
    pub message: String,
    /// Technical detail such as an HRESULT. Shown in logs and diagnostics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    pub fn state(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidState, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// Message and detail on one line, for logs.
    pub fn log_line(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{} [{:?}: {}]", self.message, self.kind, detail),
            None => format!("{} [{:?}]", self.message, self.kind),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        use std::io::ErrorKind as Io;
        let kind = match err.kind() {
            Io::NotFound => ErrorKind::NotFound,
            Io::PermissionDenied => ErrorKind::PermissionDenied,
            Io::AlreadyExists => ErrorKind::AlreadyExists,
            Io::StorageFull | Io::QuotaExceeded => ErrorKind::DiskFull,
            Io::TimedOut => ErrorKind::Timeout,
            Io::InvalidInput | Io::InvalidFilename => ErrorKind::InvalidInput,
            _ => ErrorKind::Io,
        };
        Error::new(kind, err.to_string())
    }
}

/// HRESULTs that map to something more useful than "backend error".
fn kind_for_hresult(code: i32) -> ErrorKind {
    match code as u32 {
        // E_ACCESSDENIED
        0x8007_0005 => ErrorKind::PermissionDenied,
        // DXGI device removed / hung / reset, driver internal error
        0x887A_0005..=0x887A_0007 | 0x887A_0020 => ErrorKind::DeviceLost,
        // DXGI_ERROR_ACCESS_LOST
        0x887A_0026 => ErrorKind::DeviceLost,
        // DXGI_ERROR_UNSUPPORTED, E_NOTIMPL, E_NOINTERFACE
        0x887A_0004 | 0x8000_4001 | 0x8000_4002 => ErrorKind::Unsupported,
        // DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
        0x887A_0022 => ErrorKind::DeviceBusy,
        // AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_RESOURCES_INVALIDATED
        0x8889_0004 | 0x8889_0026 => ErrorKind::DeviceLost,
        // AUDCLNT_E_DEVICE_IN_USE
        0x8889_000A => ErrorKind::DeviceBusy,
        // AUDCLNT_E_UNSUPPORTED_FORMAT, MF_E_INVALIDMEDIATYPE
        0x8889_0008 | 0xC00D_36B4 => ErrorKind::Unsupported,
        // MF_E_HW_MFT_FAILED_START_STREAMING, ERROR_SHARING_VIOLATION, ERROR_BUSY
        0xC00D_3704 | 0x8007_0020 | 0x8007_00AA => ErrorKind::DeviceBusy,
        // MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED, _PREEMPTED
        0xC00D_3EA2 => ErrorKind::DeviceLost,
        0xC00D_3EA3 => ErrorKind::DeviceBusy,
        // ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND, ERROR_DEVICE_NOT_CONNECTED
        0x8007_0490 | 0x8007_0002 => ErrorKind::NotFound,
        0x8007_048F => ErrorKind::DeviceLost,
        // E_INVALIDARG
        0x8007_0057 => ErrorKind::InvalidInput,
        // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL
        0x8007_0070 | 0x8007_0027 => ErrorKind::DiskFull,
        _ => ErrorKind::Backend,
    }
}

impl From<windows_core::Error> for Error {
    fn from(err: windows_core::Error) -> Self {
        let code = err.code().0;
        let text = err.message().trim().to_string();
        let message = if text.is_empty() {
            format!("Windows reported error 0x{code:08X}")
        } else {
            text
        };
        Error::new(kind_for_hresult(code), message)
            .with_detail(format!("HRESULT 0x{:08X}", code as u32))
    }
}

/// Adds a user-facing message while keeping the original error as detail.
pub trait Context<T> {
    fn context(self, message: impl Into<String>) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for std::result::Result<T, E> {
    fn context(self, message: impl Into<String>) -> Result<T> {
        self.map_err(|source| {
            let source: Error = source.into();
            let detail = match source.detail {
                Some(detail) => format!("{} ({detail})", source.message),
                None => source.message,
            };
            Error {
                kind: source.kind,
                message: message.into(),
                detail: Some(detail),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_keeps_kind_and_moves_cause_to_detail() {
        let io = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let err = std::result::Result::<(), _>::Err(io)
            .context("Could not write")
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::DiskFull);
        assert_eq!(err.message, "Could not write");
        assert!(err.detail.is_some());
    }

    #[test]
    fn hresults_map_to_kinds() {
        let lost = windows_core::Error::from_hresult(windows_core::HRESULT(0x887A0005u32 as i32));
        assert_eq!(Error::from(lost).kind, ErrorKind::DeviceLost);
        let denied = windows_core::Error::from_hresult(windows_core::HRESULT(0x80070005u32 as i32));
        assert_eq!(Error::from(denied).kind, ErrorKind::PermissionDenied);
    }

    #[test]
    fn serializes_for_the_ui() {
        let json = serde_json::to_value(Error::invalid("Bad name")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "invalid_input", "message": "Bad name"})
        );
    }
}
