//! Two running programs must not use the same data folder, because both would write to
//! the same files. A second start shows the window of the first.

use std::path::Path;

use recadra_core::{Context, Result};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::HSTRING;

struct Handle(HANDLE);

// SAFETY: handles of events and mutexes can be used by all threads.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: owned and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The right to use a data folder, kept until the end of the program.
pub struct Instance {
    _mutex: Handle,
    started_again: Handle,
}

/// The same for every version of the program, unlike the hashes of the standard library.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Returns nothing if the program is already running with this folder. Its window is
/// shown then.
pub fn claim(folder: &Path) -> Result<Option<Instance>> {
    let folder = std::path::absolute(folder)?
        .to_string_lossy()
        .to_lowercase();
    let name = |what: &str| HSTRING::from(format!(r"Local\Recadra {what} {:x}", hash(&folder)));
    let failed = "The program could not check whether it is already running.";
    // SAFETY: the names are terminated strings. The handles are owned by the result.
    unsafe {
        let started_again =
            Handle(CreateEventW(None, false, false, &name("start")).context(failed)?);
        let mutex = CreateMutexW(None, false, &name("instance"));
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        let mutex = Handle(mutex.context(failed)?);
        if taken {
            // The other program may otherwise not bring its window to the front.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(started_again.0).context(failed)?;
            return Ok(None);
        }
        Ok(Some(Instance {
            _mutex: mutex,
            started_again,
        }))
    }
}

impl Instance {
    /// Calls `show` whenever the program is started again.
    pub fn on_repeated_start(self, show: impl Fn() + Send + 'static) -> Result<()> {
        std::thread::Builder::new()
            .name("instance".into())
            .spawn(move || {
                // Moves everything into the thread, which ends with the program.
                let instance = self;
                loop {
                    // SAFETY: the handle is valid while `instance` exists.
                    unsafe { WaitForSingleObject(instance.started_again.0, INFINITE) };
                    show();
                }
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_folder_is_used_only_once() {
        let folder = std::env::temp_dir().join(format!("recadra-instance-{}", std::process::id()));
        let first = claim(&folder)
            .unwrap()
            .expect("nobody else uses this folder");
        assert!(claim(&folder.join("other")).unwrap().is_some());
        let (sender, shown) = mpsc::channel();
        first
            .on_repeated_start(move || sender.send(()).unwrap())
            .unwrap();
        // The spelling of the path makes no difference.
        let same = folder.to_string_lossy().to_uppercase();
        assert!(claim(Path::new(&same)).unwrap().is_none());
        shown
            .recv_timeout(Duration::from_secs(5))
            .expect("the first program was not told");
    }
}
