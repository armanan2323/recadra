//! Rational frame rates.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::clock::NS_PER_SEC;
use crate::error::{Error, Result};

/// A frame rate as a fraction, so that 59.94 is exactly 60000/1001.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::whole(60)
    }
}

impl FrameRate {
    pub const MAX_FPS: u32 = 240;

    pub const fn whole(fps: u32) -> Self {
        Self { num: fps, den: 1 }
    }

    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Time of frame `index` relative to frame zero, in nanoseconds.
    ///
    /// Computed from the index rather than by accumulating durations, so
    /// rounding errors never build up over a long session.
    pub fn frame_time_ns(self, index: i64) -> i64 {
        (index as i128 * self.den as i128 * NS_PER_SEC as i128 / self.num as i128) as i64
    }

    /// Index of the frame that is on screen at `ns` after frame zero.
    pub fn frame_index_at(self, ns: i64) -> i64 {
        (ns as i128 * self.num as i128).div_euclid(self.den as i128 * NS_PER_SEC as i128) as i64
    }

    pub fn frame_duration_ns(self) -> i64 {
        self.frame_time_ns(1)
    }

    pub fn validate(self) -> Result<()> {
        if self.num == 0 || self.den == 0 {
            return Err(Error::invalid("The frame rate must be greater than zero."));
        }
        let fps = self.as_f64();
        if !(1.0..=Self::MAX_FPS as f64).contains(&fps) {
            return Err(Error::invalid(format!(
                "The frame rate must be between 1 and {} FPS.",
                Self::MAX_FPS
            )));
        }
        Ok(())
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{:.2}", self.as_f64())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn ntsc_does_not_drift_over_ten_hours() {
        let fps = FrameRate::new(60000, 1001);
        let frames = 60000 * 36;
        assert_eq!(fps.frame_time_ns(frames), 1001 * 36 * NS_PER_SEC);
    }

    #[test]
    fn rejects_nonsense() {
        assert!(FrameRate::new(0, 1).validate().is_err());
        assert!(FrameRate::new(60, 0).validate().is_err());
        assert!(FrameRate::whole(1000).validate().is_err());
        assert!(FrameRate::whole(60).validate().is_ok());
    }

    proptest! {
        #[test]
        fn index_and_time_round_trip(index in 0i64..100_000_000, pick in 0usize..6) {
            let fps = [
                FrameRate::whole(60), FrameRate::whole(30), FrameRate::new(30000, 1001),
                FrameRate::new(60000, 1001), FrameRate::new(24000, 1001), FrameRate::whole(144),
            ][pick];
            // Rounding down to a whole nanosecond can land just before the frame.
            let t = fps.frame_time_ns(index) + 1;
            prop_assert_eq!(fps.frame_index_at(t), index);
        }
    }
}
