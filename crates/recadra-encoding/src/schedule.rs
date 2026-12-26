//! Which part of the media timeline belongs to an output.
//!
//! The engine counts output frames in *ticks*. Tick 0 is at a fixed time and all others
//! follow at the frame rate. An output starts, pauses and stops exactly at ticks. Sound
//! is cut to the sample at the same moments, so it cannot drift away from the picture.

use recadra_core::clock::NS_PER_SEC;
use recadra_core::{FrameRate, Timestamp};

#[derive(Debug, Clone)]
pub struct Schedule {
    origin: Timestamp,
    fps: FrameRate,
    sample_rate: u32,
    /// Recorded ranges of ticks. Only the last one can be open.
    ranges: Vec<Range>,
    stopped: bool,
}

#[derive(Debug, Clone, Copy)]
struct Range {
    start: u64,
    end: Option<u64>,
}

/// Part of a sound block that is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// First sample inside the block.
    pub offset: usize,
    pub len: usize,
    /// Position in the output, counted in samples from its beginning.
    pub position: i64,
}

impl Schedule {
    /// `origin` is the time of tick 0.
    pub fn new(origin: Timestamp, fps: FrameRate, sample_rate: u32, first_tick: u64) -> Self {
        let ranges = vec![Range {
            start: first_tick,
            end: None,
        }];
        Self {
            origin,
            fps,
            sample_rate,
            ranges,
            stopped: false,
        }
    }

    pub fn pause(&mut self, tick: u64) {
        if let Some(range) = self.ranges.last_mut()
            && range.end.is_none()
        {
            range.end = Some(tick.max(range.start));
        }
    }

    pub fn resume(&mut self, tick: u64) {
        if !self.stopped
            && let Some(Range { end: Some(end), .. }) = self.ranges.last()
        {
            let start = tick.max(*end);
            self.ranges.push(Range { start, end: None });
        }
    }

    /// Ends the output. The frame of `tick` is not part of it any more.
    pub fn stop(&mut self, tick: u64) {
        self.pause(tick);
        self.stopped = true;
    }

    pub fn is_paused(&self) -> bool {
        self.ranges.last().is_some_and(|r| r.end.is_some())
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Number of the frame in the output, or `None` when the tick is not recorded.
    pub fn frame_index(&self, tick: u64) -> Option<u64> {
        let mut before = 0;
        for range in &self.ranges {
            if tick < range.start {
                return None;
            }
            match range.end {
                Some(end) if tick >= end => before += end - range.start,
                _ => return Some(before + tick - range.start),
            }
        }
        None
    }

    /// Frames up to `tick`, or all frames if the output has ended.
    pub fn frames_until(&self, tick: u64) -> u64 {
        self.ranges
            .iter()
            .map(|r| r.end.unwrap_or(tick).min(tick).saturating_sub(r.start))
            .sum()
    }

    /// Total number of frames once the output is stopped.
    pub fn total_frames(&self) -> Option<u64> {
        self.stopped.then(|| self.frames_until(u64::MAX))
    }

    /// Position of a frame in samples from the beginning.
    fn sample_at(&self, frame: u64) -> i64 {
        let ns = self.fps.frame_time_ns(frame as i64) as i128;
        ((ns * self.sample_rate as i128 + NS_PER_SEC as i128 / 2) / NS_PER_SEC as i128) as i64
    }

    /// Total number of samples once the output is stopped.
    pub fn total_samples(&self) -> Option<i64> {
        self.total_frames().map(|n| self.sample_at(n))
    }

    /// Finds the recorded parts of a sound block with `len` samples starting at `time`.
    pub fn pieces(&self, time: Timestamp, len: usize) -> Vec<Piece> {
        let ns = (time - self.origin) as i128 * self.sample_rate as i128;
        let block = (ns.div_euclid(NS_PER_SEC as i128)
            + (ns.rem_euclid(NS_PER_SEC as i128) * 2 >= NS_PER_SEC as i128) as i128)
            as i64;
        let mut pieces = Vec::new();
        let mut frames = 0;
        for range in &self.ranges {
            let start = self.sample_at(range.start);
            let position = self.sample_at(frames);
            let end = range.end.map_or(i64::MAX, |end| {
                frames += end - range.start;
                // Rounding must not create gaps between ranges.
                start + self.sample_at(frames) - position
            });
            let from = start.max(block);
            let to = end.min(block + len as i64);
            if from < to {
                pieces.push(Piece {
                    offset: (from - block) as usize,
                    len: (to - from) as usize,
                    position: position + from - start,
                });
            }
        }
        pieces
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: Timestamp = Timestamp(123_456_789);

    fn schedule(first: u64) -> Schedule {
        Schedule::new(ORIGIN, FrameRate::whole(60), 48_000, first)
    }

    #[test]
    fn frames_are_numbered_without_the_pauses() {
        let mut s = schedule(100);
        assert_eq!(s.frame_index(99), None);
        assert_eq!(s.frame_index(100), Some(0));
        s.pause(110);
        assert!(s.is_paused());
        assert_eq!(s.frame_index(109), Some(9));
        assert_eq!(s.frame_index(110), None);
        s.resume(150);
        assert_eq!(s.frame_index(149), None);
        assert_eq!(s.frame_index(150), Some(10));
        s.stop(160);
        assert_eq!(s.frame_index(160), None);
        assert_eq!(s.total_frames(), Some(20));
        assert_eq!(s.total_samples(), Some(16_000));
        // Nothing can be appended after the end.
        s.resume(170);
        assert_eq!(s.frame_index(171), None);
    }

    /// Feeds continuous blocks and checks that every output sample appears once.
    fn collect(s: &Schedule, blocks: std::ops::Range<i64>) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for b in blocks {
            let time = Timestamp((ORIGIN.as_ns() / 10_000_000 + b) * 10_000_000);
            for p in s.pieces(time, 480) {
                for i in 0..p.len as i64 {
                    let media = b * 480 + p.offset as i64 + i;
                    out.push((p.position + i, media));
                }
            }
        }
        out
    }

    #[test]
    fn sound_is_cut_to_the_sample() {
        for fps in [FrameRate::whole(60), FrameRate::new(30_000, 1001)] {
            let mut s = Schedule::new(ORIGIN, fps, 48_000, 7);
            s.pause(20);
            s.resume(33);
            s.pause(34);
            s.resume(35);
            s.stop(50);
            let samples = collect(&s, 0..300);
            assert_eq!(samples.len() as i64, s.total_samples().unwrap());
            for (i, (position, _)) in samples.iter().enumerate() {
                assert_eq!(*position, i as i64, "no gaps and no overlaps");
            }
            // The sound at the first frame is the sound from the time of that frame.
            let first_block = ORIGIN.as_ns() / 10_000_000 * 10_000_000;
            let media_ns = first_block + samples[0].1 * 1_000_000_000 / 48_000;
            let frame_ns = ORIGIN.as_ns() + fps.frame_time_ns(7);
            assert!(
                (media_ns - frame_ns).abs() <= 21_000,
                "{} ns",
                media_ns - frame_ns
            );
        }
    }

    #[test]
    fn stopping_while_paused_ends_at_the_pause() {
        let mut s = schedule(0);
        s.pause(30);
        s.stop(100);
        assert_eq!(s.total_frames(), Some(30));
        assert_eq!(s.frames_until(1000), 30);
        let mut empty = schedule(5);
        empty.stop(5);
        assert_eq!(empty.total_samples(), Some(0));
    }
}
