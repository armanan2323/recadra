//! The media clock.
//!
//! Every timestamp in Rift Studio is a number of nanoseconds on the timeline of
//! the Windows performance counter (QPC). The same counter stamps Windows
//! Graphics Capture frames (`SystemRelativeTime`) and WASAPI packets
//! (`pu64QPCPosition`), so video and audio from different devices can be placed
//! on one timeline without guessing offsets.
//!
//! The counter is monotonic and is not affected by wall-clock changes.

use std::ops::{Add, Sub};
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Nanoseconds in one second.
pub const NS_PER_SEC: i64 = 1_000_000_000;

/// A point on the media timeline, in nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// Converts a value in 100-nanosecond units, the unit used by Windows
    /// Graphics Capture, WASAPI and Media Foundation.
    pub const fn from_100ns(value: i64) -> Self {
        Self(value * 100)
    }

    pub const fn as_ns(self) -> i64 {
        self.0
    }

    pub fn as_ms_f64(self) -> f64 {
        self.0 as f64 / 1_000_000.0
    }

    /// Adds a signed number of nanoseconds.
    pub const fn offset_ns(self, ns: i64) -> Self {
        Self(self.0 + ns)
    }

    /// Time elapsed since `earlier`, or zero when `earlier` is in the future.
    pub fn saturating_since(self, earlier: Timestamp) -> Duration {
        Duration::from_nanos((self.0 - earlier.0).max(0) as u64)
    }
}

impl Sub for Timestamp {
    /// Signed difference in nanoseconds.
    type Output = i64;
    fn sub(self, rhs: Self) -> i64 {
        self.0 - rhs.0
    }
}

impl Add<Duration> for Timestamp {
    type Output = Timestamp;
    fn add(self, rhs: Duration) -> Timestamp {
        Timestamp(self.0 + rhs.as_nanos() as i64)
    }
}

fn frequency() -> i64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut value = 0i64;
        // SAFETY: `value` is a valid, writable i64. The call cannot fail on any
        // Windows version this application supports (documented since Windows XP).
        let ok = unsafe { QueryPerformanceFrequency(&mut value) };
        if ok.is_err() || value <= 0 {
            10_000_000
        } else {
            value
        }
    })
}

/// Converts raw performance counter ticks to a timestamp.
pub fn from_ticks(ticks: i64) -> Timestamp {
    let freq = frequency() as i128;
    Timestamp((ticks as i128 * NS_PER_SEC as i128 / freq) as i64)
}

/// Current time on the media timeline.
pub fn now() -> Timestamp {
    let mut ticks = 0i64;
    // SAFETY: `ticks` is a valid, writable i64. See `frequency` for failure notes.
    let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
    from_ticks(ticks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_monotonic_and_advances() {
        let a = now();
        std::thread::sleep(Duration::from_millis(5));
        let b = now();
        assert!(b > a);
        let elapsed = b.saturating_since(a);
        assert!(elapsed >= Duration::from_millis(4), "elapsed {elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
    }

    #[test]
    fn hundred_nanosecond_units_convert() {
        assert_eq!(Timestamp::from_100ns(10_000_000).as_ns(), NS_PER_SEC);
    }

    #[test]
    fn saturating_since_never_goes_negative() {
        assert_eq!(Timestamp(5).saturating_since(Timestamp(10)), Duration::ZERO);
    }
}
