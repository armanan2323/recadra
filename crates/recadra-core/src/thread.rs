//! Helpers for threads that work in real time.

use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThread,
    SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_core::{PCWSTR, w};

use crate::clock::{Timestamp, now};

/// Sleeps until a point in time with a precision of about half a millisecond.
/// Returns at once when the time has passed.
pub fn sleep_until(time: Timestamp) {
    let left = time - now();
    if left > 0 {
        // The standard library uses a high-resolution timer on Windows.
        std::thread::sleep(Duration::from_nanos(left as u64));
    }
}

/// Lets games, recordings and streams go first. For threads that only do work in the
/// background and end with it.
pub fn work_in_background() {
    // SAFETY: only affects the current thread. Failure means normal priority.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Raises the priority of the current thread through the Windows multimedia
/// scheduler while the value exists.
pub struct MediaPriority {
    handle: HANDLE,
}

impl MediaPriority {
    fn new(task: PCWSTR) -> Option<Self> {
        let mut index = 0;
        // SAFETY: a constant task name and a writable index. Failure only means normal
        // priority.
        unsafe { AvSetMmThreadCharacteristicsW(task, &mut index) }
            .ok()
            .map(|handle| Self { handle })
    }

    /// For threads that must deliver sound without gaps.
    pub fn audio() -> Option<Self> {
        Self::new(w!("Pro Audio"))
    }

    /// For threads that must deliver pictures in time.
    pub fn video() -> Option<Self> {
        Self::new(w!("Capture"))
    }
}

impl Drop for MediaPriority {
    fn drop(&mut self) {
        // SAFETY: the handle comes from this thread. The type is not `Send` because
        // `HANDLE` contains a pointer.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much too late the thread typically wakes up, in nanoseconds.
    fn typical_delay() -> i64 {
        let mut late = [0; 20].map(|_| {
            let target = now() + Duration::from_millis(4);
            sleep_until(target);
            now() - target
        });
        late.sort_unstable();
        assert!(late[0] >= 0, "woke up early");
        late[10]
    }

    #[test]
    fn sleeping_is_precise() {
        let _priority = MediaPriority::video();
        // Other tests run many threads with the same priority at the same time, so not every
        // round is good. The usual timer of Windows is 11 ms late in all of them.
        let rounds: Vec<i64> = std::iter::repeat_with(typical_delay)
            .take(50)
            .scan(true, |go_on, late| {
                std::mem::replace(go_on, late >= 2_000_000).then_some(late)
            })
            .collect();
        assert!(
            rounds.last().is_some_and(|late| *late < 2_000_000),
            "typically late by {rounds:?} ns"
        );
        sleep_until(Timestamp(0));
    }
}
