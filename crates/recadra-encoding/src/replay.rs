//! Keeps the last seconds of an output in memory, so that they can be saved afterwards.
//!
//! Only encoded data is kept, which needs about as much memory as the file will need on the
//! disk. A video can only begin with a keyframe. The memory therefore always holds complete
//! groups of pictures, and the oldest group goes when the others are long enough.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use recadra_core::{Error, ErrorKind, Result};
use recadra_ffmpeg::Packet;

use crate::recording::{FileSink, FileSinkConfig};
use crate::session::{PacketSink, StreamInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayLimits {
    /// What a replay contains at least, if there was enough time. It begins with the keyframe
    /// before that.
    pub length: Duration,
    /// Memory for the encoded data. Replays get shorter when it is used up.
    pub bytes: usize,
}

/// What a replay would contain right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayContent {
    pub length: Duration,
    pub bytes: usize,
}

struct Track {
    /// In the order of decoding.
    packets: VecDeque<Packet>,
    /// Encoders for sound begin with some silence. Players leave out as much at the beginning
    /// of the file, so the sound has to begin earlier than the video.
    padding: i64,
}

impl Track {
    /// Whether a packet belongs to a video that begins at `start`.
    fn wants(&self, packet: &Packet, start: i64) -> bool {
        packet.pts_ns().is_some_and(|t| t >= start - self.padding)
    }
}

/// All times are in nanoseconds since the beginning of the output.
struct Kept {
    limits: ReplayLimits,
    streams: Arc<Vec<StreamInfo>>,
    /// Asks the encoder for a keyframe.
    keyframe: Arc<AtomicBool>,
    /// The first one is the video. It is empty or begins with a keyframe.
    tracks: Vec<Track>,
    /// When the keyframes of the video are shown, the oldest first.
    keyframes: VecDeque<i64>,
    /// Length of one picture, and where the newest one ends.
    frame: i64,
    end: i64,
    bytes: usize,
}

impl Kept {
    fn start(&mut self, streams: Vec<StreamInfo>, keyframe: Arc<AtomicBool>) {
        self.clear();
        self.tracks = streams
            .iter()
            .map(|s| Track {
                packets: VecDeque::new(),
                padding: s.params.padding_ns(),
            })
            .collect();
        let rate = streams.first().and_then(|s| s.params.frame_rate);
        self.frame = rate.map_or(0, |rate| rate.frame_time_ns(1));
        self.streams = Arc::new(streams);
        self.keyframe = keyframe;
        self.end = 0;
    }

    fn clear(&mut self) {
        for track in &mut self.tracks {
            track.packets.clear();
        }
        self.keyframes.clear();
        self.bytes = 0;
    }

    fn add(&mut self, packet: Packet, stream: usize) {
        if stream == 0 && !self.expect_picture(&packet) {
            return;
        }
        let Some(track) = self.tracks.get_mut(stream) else {
            return;
        };
        self.bytes += packet.size();
        track.packets.push_back(packet);
        self.trim();
    }

    /// Notes the times of a picture. Returns whether it can be used.
    fn expect_picture(&mut self, packet: &Packet) -> bool {
        let Some(time) = packet.pts_ns() else {
            return false;
        };
        // For example because the computer slept. Nothing older is from the last seconds.
        if time - self.end > self.length() && !self.keyframes.is_empty() {
            self.keyframes.clear();
            self.drop_before(time);
            self.keyframe.store(!packet.is_key(), Ordering::Release);
        }
        self.end = self.end.max(time + self.frame);
        if packet.is_key() {
            self.keyframes.push_back(time);
        }
        // Without a keyframe before it, nothing can be shown.
        !self.keyframes.is_empty()
    }

    fn length(&self) -> i64 {
        i64::try_from(self.limits.length.as_nanos()).unwrap_or(i64::MAX)
    }

    /// Lets go of what is too old or does not fit into the memory.
    fn trim(&mut self) {
        while let Some(&next) = self.keyframes.get(1) {
            if self.end - next < self.length() && self.bytes <= self.limits.bytes {
                return;
            }
            // The oldest group of pictures ends where the next one begins.
            self.keyframes.pop_front();
            self.drop_before(next);
        }
        // Not even one group fits.
        if self.bytes > self.limits.bytes {
            self.clear();
        }
    }

    fn drop_before(&mut self, time: i64) {
        for track in &mut self.tracks {
            while let Some(packet) = track.packets.front()
                && !track.wants(packet, time)
            {
                self.bytes -= packet.size();
                track.packets.pop_front();
            }
        }
    }

    fn content(&self) -> ReplayContent {
        let length = self.keyframes.front().map_or(0, |start| self.end - start);
        ReplayContent {
            length: Duration::from_nanos(length.max(0) as u64),
            bytes: self.bytes,
        }
    }

    /// Everything from the first keyframe to the newest picture, with times that begin at zero.
    fn copy(&self) -> Result<Vec<VecDeque<Packet>>> {
        let Some(&start) = self.keyframes.front() else {
            return Err(Error::state("There is nothing to save yet."));
        };
        let copy = |track: &Track| {
            // Pictures before the keyframe refer to the group before it. Sound can be newer than
            // the last picture, which would then stand still at the end.
            let ended = |p: &Packet| p.pts_ns().is_none_or(|t| t >= self.end);
            let wanted = track.packets.iter();
            wanted
                .filter(|p| track.wants(p, start) && !ended(p))
                .map(|packet| {
                    let mut packet = packet.try_clone()?;
                    packet.shift(-packet.time_base().from_ns(start));
                    Ok(packet)
                })
                .collect()
        };
        self.tracks.iter().map(copy).collect()
    }
}

/// The last seconds of an output.
pub struct ReplayBuffer(Mutex<Kept>);

impl ReplayBuffer {
    pub fn new(limits: ReplayLimits) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Kept {
            limits,
            streams: Arc::default(),
            keyframe: Arc::default(),
            tracks: Vec::new(),
            keyframes: VecDeque::new(),
            frame: 0,
            end: 0,
            bytes: 0,
        })))
    }

    /// Receives the output that is kept.
    pub fn sink(self: &Arc<Self>) -> ReplaySink {
        ReplaySink(self.clone())
    }

    pub fn set_length(&self, length: Duration) {
        let mut kept = self.0.lock();
        kept.limits.length = length;
        kept.trim();
    }

    pub fn content(&self) -> ReplayContent {
        self.0.lock().content()
    }

    /// Writes what is kept into a new file and returns its length. The output goes on in the
    /// meantime, and everything stays available for the next replay.
    pub fn save(&self, file: FileSinkConfig) -> Result<Duration> {
        let (streams, tracks, content) = {
            let kept = self.0.lock();
            // Only references to the data are copied, so the output does not have to wait.
            (kept.streams.clone(), kept.copy()?, kept.content())
        };
        let path = file.path.clone();
        write(FileSink::new(file), &streams, tracks).map_err(|e| {
            if e.kind != ErrorKind::AlreadyExists {
                // The replay is still in the memory. A part of it is of no use.
                let _ = std::fs::remove_file(&path);
            }
            if e.kind == ErrorKind::DiskFull {
                let message = "There is not enough free space on the disk to save the replay.";
                return Error {
                    message: message.into(),
                    ..e
                };
            }
            e
        })?;
        Ok(content.length)
    }
}

fn write(
    mut file: FileSink,
    streams: &[StreamInfo],
    mut tracks: Vec<VecDeque<Packet>>,
) -> Result<()> {
    file.open(streams)?;
    // Files keep picture and sound of the same moment close together.
    let next = |tracks: &[VecDeque<Packet>]| {
        let times = tracks.iter().enumerate();
        times
            .filter_map(|(n, track)| Some((track.front()?.dts_ns(), n)))
            .min()
            .map(|(_, n)| n)
    };
    while let Some(stream) = next(&tracks) {
        if let Some(packet) = tracks[stream].pop_front() {
            file.write(packet, stream)?;
        }
    }
    file.finish()
}

/// Puts an output into a [`ReplayBuffer`].
pub struct ReplaySink(Arc<ReplayBuffer>);

impl PacketSink for ReplaySink {
    fn start(&mut self, streams: Vec<StreamInfo>, keyframe: Arc<AtomicBool>) -> Result<()> {
        self.0.0.lock().start(streams, keyframe);
        Ok(())
    }

    fn write(&mut self, mut packet: Packet, stream: usize) -> Result<()> {
        packet.compact()?;
        self.0.0.lock().add(packet, stream);
        Ok(())
    }

    /// Frees the memory. Without the output, nothing could be added any more.
    fn finish(&mut self) -> Result<()> {
        self.0.0.lock().clear();
        Ok(())
    }
}
