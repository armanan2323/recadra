//! Stream keys in the Windows Credential Manager.

use std::time::{Duration, Instant};

use recadra_core::{APP_NAME, Context, Error, ErrorKind, FORMER_NAME, Result};
use recadra_project::StreamServer;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
    CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

/// Largest value that Windows stores.
const MAX_BYTES: usize = 2560;

/// Windows keeps the credentials of all programs together. While another program changes
/// one, the old state may be found for up to 90 ms, and sometimes a change is lost without
/// an error. A change therefore counts when it is found twice with this time in between.
const SETTLE: Duration = Duration::from_millis(100);

/// How often a change that was lost is repeated.
const ATTEMPTS: usize = 8;

/// Keeps secrets outside of the settings files.
pub trait SecretStore: Send + Sync {
    fn read(&self, name: &str) -> Result<Option<String>>;
    fn write(&self, name: &str, secret: &str) -> Result<()>;
    /// Removing a secret that does not exist is not an error.
    fn delete(&self, name: &str) -> Result<()>;
}

/// Name under which a key of a profile is stored.
pub fn key_name(profile: &str, server: StreamServer) -> String {
    let name = format!("{APP_NAME}/stream-key/{profile}");
    match server {
        // As it was before there could be a second one.
        StreamServer::First => name,
        StreamServer::Second => name + "/second",
    }
}

/// The same until version 0.2.0, when the program had another name and only one server.
pub fn former_key_name(profile: &str) -> String {
    format!("{FORMER_NAME}/stream-key/{profile}")
}

/// Secrets of the signed-in Windows user, encrypted by Windows.
#[derive(Debug, Default, Clone, Copy)]
pub struct CredentialManager;

fn is_missing(error: &windows::core::Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

impl CredentialManager {
    fn find(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let mut raw = std::ptr::null_mut();
        // SAFETY: the name is terminated and `raw` receives a buffer that is freed below.
        let found = unsafe { CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &mut raw) };
        match found {
            Err(e) if is_missing(&e) => return Ok(None),
            other => other.context("The stream key could not be read from Windows.")?,
        }
        // SAFETY: the call succeeded, so `raw` points to a credential with a blob of the
        // given size. It is copied before the buffer is freed exactly once.
        let bytes = unsafe {
            let credential = &*raw;
            let bytes = if credential.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .to_vec()
            };
            CredFree(raw.cast());
            bytes
        };
        Ok(Some(bytes))
    }

    /// Waits a moment for a state and returns whether it was found.
    fn becomes(&self, name: &str, wanted: Option<&[u8]>) -> Result<bool> {
        let start = Instant::now();
        loop {
            if self.find(name)?.as_deref() == wanted {
                return Ok(true);
            }
            if start.elapsed() > SETTLE {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Repeats a change until it lasts.
    fn change(
        &self,
        name: &str,
        wanted: Option<&[u8]>,
        problem: &str,
        apply: impl Fn() -> windows::core::Result<()>,
    ) -> Result<()> {
        for _ in 0..ATTEMPTS {
            apply().context(problem)?;
            if self.becomes(name, wanted)? {
                std::thread::sleep(SETTLE);
                if self.becomes(name, wanted)? {
                    return Ok(());
                }
            }
            tracing::debug!("Windows lost a change of a credential, repeating it");
        }
        Err(Error::new(ErrorKind::Io, problem))
    }
}

impl SecretStore for CredentialManager {
    fn read(&self, name: &str) -> Result<Option<String>> {
        let start = Instant::now();
        let mut found = self.find(name)?;
        while found.is_none() && start.elapsed() < SETTLE {
            std::thread::sleep(Duration::from_millis(10));
            found = self.find(name)?;
        }
        found.map(String::from_utf8).transpose().map_err(|_| {
            Error::new(
                ErrorKind::InvalidInput,
                "The stored stream key is damaged. Enter it again.",
            )
        })
    }

    fn write(&self, name: &str, secret: &str) -> Result<()> {
        if secret.len() > MAX_BYTES {
            return Err(Error::invalid("The stream key is too long."));
        }
        let problem = "The stream key could not be stored in the Windows Credential Manager.";
        self.change(name, Some(secret.as_bytes()), problem, || {
            let mut target: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let mut user: Vec<u16> = APP_NAME.encode_utf16().chain([0]).collect();
            let mut blob = secret.as_bytes().to_vec();
            let credential = CREDENTIALW {
                Flags: CRED_FLAGS(0),
                Type: CRED_TYPE_GENERIC,
                TargetName: PWSTR(target.as_mut_ptr()),
                Comment: PWSTR::null(),
                LastWritten: FILETIME::default(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: PWSTR::null(),
                UserName: PWSTR(user.as_mut_ptr()),
            };
            // SAFETY: all pointers refer to buffers that live until the call returns.
            // Strings are terminated and the size of the blob is correct.
            unsafe { CredWriteW(&credential, 0) }
        })
    }

    fn delete(&self, name: &str) -> Result<()> {
        let problem = "The stored stream key could not be removed.";
        self.change(name, None, problem, || {
            // SAFETY: the name is terminated.
            match unsafe { CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None) } {
                Err(e) if is_missing(&e) => Ok(()),
                other => other,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_survive_and_can_be_removed() {
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = CredentialManager.delete(&self.0);
            }
        }
        let name = Cleanup(format!("Recadra test/{}", recadra_core::ProfileId::new()));
        let store = CredentialManager;
        assert_eq!(store.read(&name.0).unwrap(), None);
        store.write(&name.0, "test-key-ä").unwrap();
        assert_eq!(store.read(&name.0).unwrap().as_deref(), Some("test-key-ä"));
        store.write(&name.0, "other").unwrap();
        assert_eq!(store.read(&name.0).unwrap().as_deref(), Some("other"));
        assert!(store.write(&name.0, &"x".repeat(MAX_BYTES + 1)).is_err());
        store.delete(&name.0).unwrap();
        store.delete(&name.0).unwrap();
        assert_eq!(store.read(&name.0).unwrap(), None);
    }
}
