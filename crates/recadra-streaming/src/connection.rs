//! The network side of a stream.
//!
//! One thread connects, sends and reconnects. Packets reach it through a queue whose
//! length is limited in time. When the connection is too slow, pictures are left out up to
//! the next keyframe, while sound continues. The delay of the stream therefore stays small.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use recadra_core::{APP_NAME, APP_VERSION, Error, ErrorKind, Result};
use recadra_encoding::StreamInfo;
use recadra_ffmpeg::{Interrupt, Muxer, MuxerStream, Packet, collect_errors};
use recadra_project::ReconnectSettings;
use serde::Serialize;
use ts_rs::TS;

use crate::address::{ServerAddress, StreamKey};
use crate::explain;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// A server that accepts nothing for this long counts as lost.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Time for sending the rest and saying goodbye at the end.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(4);

/// Media time that may wait in the queue before pictures are left out.
const MAX_QUEUE_NS: i64 = 2_000_000_000;

/// Remaining queue at which pictures are sent again after a jam.
const RESUME_QUEUE_NS: i64 = 400_000_000;

/// Beyond this even sound is discarded.
const MAX_BACKLOG_NS: i64 = 4 * MAX_QUEUE_NS;

/// The connection has to last this long before the number of attempts starts again.
const STABLE: Duration = Duration::from_secs(30);

/// Video is always the first stream of an output.
const VIDEO: usize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NetworkPhase {
    Connecting,
    Live,
    /// The connection was lost and will be established again.
    Reconnecting,
    /// All attempts have failed. Another server still gets the stream, so that the user can
    /// try it again.
    Failed,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct NetworkStatus {
    pub phase: NetworkPhase,
    pub sent_bytes: u64,
    pub sent_kbps: u32,
    /// Pictures that did not reach the server because the connection was slow or
    /// interrupted.
    pub dropped: u64,
    /// How full the queue is, from 0 to 1.
    pub congestion: f32,
    /// How often the connection was lost.
    pub interruptions: u32,
    /// Number of the current attempt to reconnect, starting with 1.
    pub attempt: u32,
    pub max_attempts: u32,
    /// Time until the next attempt. Nothing while it is running.
    pub retry_in_ms: Option<u32>,
    /// Why the connection was lost or could not be established again.
    pub problem: Option<String>,
}

/// Waiting times between attempts. Each is twice as long as the one before.
#[derive(Debug, Clone)]
pub struct Backoff {
    settings: ReconnectSettings,
    attempt: u32,
}

impl Backoff {
    pub fn new(settings: ReconnectSettings) -> Self {
        Self {
            settings,
            attempt: 0,
        }
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Number of the attempt after the last delay.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Time to wait before the next attempt, or nothing when it is time to give up.
    pub fn next_delay(&mut self) -> Option<Duration> {
        let s = &self.settings;
        if !s.enabled || self.attempt >= s.max_attempts {
            return None;
        }
        let factor = 1u64 << self.attempt.min(32);
        self.attempt += 1;
        let seconds = (s.initial_delay_s as u64)
            .saturating_mul(factor)
            .min(s.max_delay_s as u64);
        Some(Duration::from_secs(seconds))
    }
}

/// Where a stream goes.
#[derive(Clone)]
pub(crate) struct Target {
    pub address: ServerAddress,
    pub key: StreamKey,
    /// Only tests with their own certificate turn this off.
    pub verify_certificate: bool,
}

struct State {
    phase: NetworkPhase,
    queue: VecDeque<(Packet, usize)>,
    /// Pictures are left out until a keyframe arrives.
    skipping: bool,
    /// A keyframe was requested for the current gap.
    asked: bool,
    /// Set at the end of the stream. The rest has to be sent until then.
    closing: Option<Instant>,
    cancelled: bool,
    retry_now: bool,
    retry_at: Option<Instant>,
    attempt: u32,
    interruptions: u32,
    problem: Option<String>,
    /// The stream cannot continue.
    failed: Option<Error>,
    sent_bytes: u64,
    dropped: u64,
    rate: (Instant, u64, u32),
}

/// State shared by the encoder side, the network thread and the user interface.
pub(crate) struct Link {
    state: Mutex<State>,
    changed: Condvar,
    interrupt: Mutex<Arc<Interrupt>>,
    keyframe: Mutex<Arc<AtomicBool>>,
    max_attempts: u32,
}

pub(crate) enum Next {
    Packet(Packet, usize),
    Close,
    Cancelled,
}

impl State {
    /// Media time between the oldest and the newest waiting packet.
    fn queued_ns(&self) -> i64 {
        let time = |p: Option<&(Packet, usize)>| p.and_then(|(p, _)| p.dts_ns());
        match (time(self.queue.front()), time(self.queue.back())) {
            (Some(first), Some(last)) => (last - first).max(0),
            _ => 0,
        }
    }

    /// Makes room after the connection was too slow.
    fn shorten_queue(&mut self) {
        let end = self.queue.back().and_then(|(p, _)| p.dts_ns()).unwrap_or(0);
        // Continue with a recent keyframe if there is one.
        let restart = self.queue.iter().rposition(|(packet, stream)| {
            *stream == VIDEO
                && packet.is_key()
                && end - packet.dts_ns().unwrap_or(0) < MAX_QUEUE_NS / 2
        });
        let mut index = 0;
        let before = self.queue.len();
        self.queue.retain(|(_, stream)| {
            let keep = *stream != VIDEO || restart.is_some_and(|r| index >= r);
            index += 1;
            keep
        });
        self.dropped += (before - self.queue.len()) as u64;
        (self.skipping, self.asked) = (restart.is_none(), false);
    }
}

impl Link {
    pub fn new(settings: &ReconnectSettings) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                phase: NetworkPhase::Connecting,
                queue: VecDeque::new(),
                skipping: false,
                asked: false,
                closing: None,
                cancelled: false,
                retry_now: false,
                retry_at: None,
                attempt: 0,
                interruptions: 0,
                problem: None,
                failed: None,
                sent_bytes: 0,
                dropped: 0,
                rate: (Instant::now(), 0, 0),
            }),
            changed: Condvar::new(),
            interrupt: Mutex::new(Interrupt::new()),
            keyframe: Mutex::default(),
            max_attempts: if settings.enabled {
                settings.max_attempts
            } else {
                0
            },
        })
    }

    pub fn set_keyframe_request(&self, flag: Arc<AtomicBool>) {
        *self.keyframe.lock() = flag;
    }

    fn request_keyframe(&self) {
        self.keyframe.lock().store(true, Ordering::Release);
    }

    /// Ends everything immediately, also while connecting.
    pub fn cancel(&self) {
        self.state.lock().cancelled = true;
        self.interrupt.lock().cancel();
        self.changed.notify_all();
    }

    /// Tries to reconnect without waiting any longer.
    pub fn retry_now(&self) {
        self.state.lock().retry_now = true;
        self.changed.notify_all();
    }

    /// The stream is over. What is still waiting is sent if that is possible in time.
    pub fn close(&self) {
        let mut state = self.state.lock();
        state.closing.get_or_insert(Instant::now() + CLOSE_TIMEOUT);
        // Ends an operation that is waiting for the server.
        self.interrupt.lock().arm(CLOSE_TIMEOUT);
        drop(state);
        self.changed.notify_all();
    }

    /// Takes a packet from the encoder. Never waits for the network. Fails as long as no
    /// further attempts to reconnect are made.
    pub fn push(&self, packet: Packet, stream: usize) -> Result<()> {
        let mut s = self.state.lock();
        // Nobody expects pictures there any more, so none of them are lost.
        if let Some(error) = &s.failed {
            return Err(error.clone());
        }
        if s.phase != NetworkPhase::Live {
            s.dropped += u64::from(stream == VIDEO);
            return Ok(());
        }
        if s.skipping {
            let jammed = s.queued_ns() > RESUME_QUEUE_NS;
            if !jammed && !s.asked {
                s.asked = true;
                self.request_keyframe();
            }
            if stream == VIDEO {
                if jammed || !packet.is_key() {
                    s.dropped += 1;
                    return Ok(());
                }
                s.skipping = false;
            }
        }
        s.queue.push_back((packet, stream));
        let queued = s.queued_ns();
        if queued > MAX_BACKLOG_NS {
            tracing::warn!("the connection is much too slow, sound is discarded");
            let pictures = s
                .queue
                .iter()
                .filter(|(_, stream)| *stream == VIDEO)
                .count();
            s.dropped += pictures as u64;
            s.queue.clear();
            (s.skipping, s.asked) = (true, false);
        } else if queued > MAX_QUEUE_NS && !s.skipping {
            s.shorten_queue();
            tracing::warn!(
                dropped = s.dropped,
                "the connection is too slow, pictures are left out"
            );
        }
        drop(s);
        self.changed.notify_all();
        Ok(())
    }

    pub fn next(&self) -> Next {
        let mut s = self.state.lock();
        loop {
            if s.cancelled {
                return Next::Cancelled;
            }
            if s.closing.is_some_and(|end| Instant::now() >= end) {
                return Next::Close;
            }
            if let Some((packet, stream)) = s.queue.pop_front() {
                return Next::Packet(packet, stream);
            }
            if s.closing.is_some() {
                return Next::Close;
            }
            self.changed.wait(&mut s);
        }
    }

    fn sent(&self, bytes: usize) {
        self.state.lock().sent_bytes += bytes as u64;
    }

    /// Time that an operation may take now.
    fn time_limit(&self, normal: Duration) -> Duration {
        match self.state.lock().closing {
            Some(end) => end.saturating_duration_since(Instant::now()).min(normal),
            None => normal,
        }
    }

    pub fn status(&self) -> NetworkStatus {
        let mut s = self.state.lock();
        let now = Instant::now();
        let (since, bytes, kbps) = s.rate;
        let passed = (now - since).as_secs_f64();
        if passed >= 1.0 {
            let kbps = (s.sent_bytes - bytes) as f64 * 8.0 / passed / 1000.0;
            s.rate = (now, s.sent_bytes, kbps as u32);
        }
        NetworkStatus {
            phase: s.phase,
            sent_bytes: s.sent_bytes,
            sent_kbps: if passed >= 1.0 { s.rate.2 } else { kbps },
            dropped: s.dropped,
            congestion: (s.queued_ns() as f64 / MAX_QUEUE_NS as f64).min(1.0) as f32,
            interruptions: s.interruptions,
            attempt: s.attempt,
            max_attempts: self.max_attempts,
            retry_in_ms: s
                .retry_at
                .map(|at| at.saturating_duration_since(now).as_millis() as u32),
            problem: s.problem.clone(),
        }
    }
}

/// An established connection.
pub(crate) struct Connection {
    muxer: Muxer,
    interrupt: Arc<Interrupt>,
    /// Media time of the first keyframe. Servers expect every connection to start at zero.
    base: Option<i64>,
    since: Instant,
}

impl Connection {
    /// Connects and announces the stream. The server has accepted it when this succeeds.
    pub fn open(target: &Target, streams: &[StreamInfo], link: &Link) -> Result<Self> {
        let interrupt = Interrupt::new();
        *link.interrupt.lock() = interrupt.clone();
        if link.state.lock().cancelled {
            interrupt.cancel();
        }
        let mut muxer = Muxer::to_url(target.address.url(), "flv", interrupt.clone())?;
        for stream in streams {
            muxer.add_stream(&stream.params, &MuxerStream::default())?;
        }
        muxer.set_metadata("encoder", &format!("{APP_NAME} {APP_VERSION}"))?;
        let option = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        let mut io = vec![
            option("rtmp_app", target.address.app()),
            // Passed separately, so that the address never contains the key.
            option("rtmp_playpath", target.key.reveal()),
            option("rtmp_tcurl", target.address.url()),
            option("tcp_nodelay", "1"),
        ];
        // Tells the server about formats that the original protocol does not know.
        let enhanced = match streams[VIDEO].params.codec_name().as_str() {
            "hevc" => Some("hvc1"),
            "av1" => Some("av01"),
            _ => None,
        };
        if let Some(codec) = enhanced {
            io.push(option("rtmp_enhanced_codecs", codec));
        }
        if target.address.is_secure() {
            io.push(option(
                "tls_verify",
                if target.verify_certificate { "1" } else { "0" },
            ));
        }
        let mux = [
            option("flvflags", "no_duration_filesize"),
            option("flush_packets", "1"),
            // Do not hold back sound for long while pictures are left out.
            option("max_interleave_delta", "200000"),
        ];
        interrupt.arm(link.time_limit(CONNECT_TIMEOUT));
        let (result, log) = collect_errors(|| muxer.write_header(&io, &mux));
        interrupt.disarm();
        result.map_err(|e| explain::connecting(e, &log))?;
        Ok(Self {
            muxer,
            interrupt,
            base: None,
            since: Instant::now(),
        })
    }

    /// Sends a packet and returns its size.
    fn send(&mut self, mut packet: Packet, stream: usize, limit: Duration) -> Result<usize> {
        let Some(time) = packet.dts_ns() else {
            return Ok(0);
        };
        let base = match self.base {
            Some(base) => base,
            None if stream == VIDEO && packet.is_key() => *self.base.insert(time),
            // Nothing can be shown before the first keyframe.
            None => return Ok(0),
        };
        if time < base {
            return Ok(0);
        }
        packet.shift(-packet.time_base().from_ns(base));
        let size = packet.size();
        self.interrupt.arm(limit);
        let (result, log) = collect_errors(|| self.muxer.write(packet, stream));
        self.interrupt.disarm();
        result.map_err(|e| explain::lost(e, &log))?;
        Ok(size)
    }

    fn finish(self, limit: Duration) {
        self.interrupt.arm(limit);
        if let Err(e) = self.muxer.finish() {
            tracing::debug!(error = %e.log_line(), "the stream was not closed cleanly");
        }
    }
}

/// The network thread.
pub(crate) struct Worker {
    pub link: Arc<Link>,
    pub target: Target,
    pub streams: Arc<Vec<StreamInfo>>,
    pub backoff: Backoff,
}

impl Worker {
    pub fn run(mut self, first: Connection) {
        let mut connection = Some(first);
        while let Some(current) = connection.take() {
            connection = match self.serve(current) {
                Some(error) => self.reconnect(error),
                None => None,
            };
        }
        let mut s = self.link.state.lock();
        s.phase = NetworkPhase::Closed;
        s.retry_at = None;
        s.queue.clear();
    }

    /// Sends packets until the stream ends or the connection is lost.
    fn serve(&mut self, mut connection: Connection) -> Option<Error> {
        loop {
            match self.link.next() {
                Next::Packet(packet, stream) => {
                    let limit = self.link.time_limit(WRITE_TIMEOUT);
                    match connection.send(packet, stream, limit) {
                        Ok(bytes) => self.link.sent(bytes),
                        Err(e) if self.is_ending() => {
                            tracing::debug!(error = %e.log_line(), "the end was not sent");
                            return None;
                        }
                        Err(e) => {
                            if connection.since.elapsed() >= STABLE {
                                self.backoff.reset();
                            }
                            return Some(e);
                        }
                    }
                }
                Next::Close => {
                    connection.finish(self.link.time_limit(CLOSE_TIMEOUT));
                    return None;
                }
                Next::Cancelled => return None,
            }
        }
    }

    fn is_ending(&self) -> bool {
        let s = self.link.state.lock();
        s.cancelled || s.closing.is_some()
    }

    fn reconnect(&mut self, error: Error) -> Option<Connection> {
        tracing::warn!(error = %error.log_line(), "stream interrupted");
        let mut last = error;
        {
            let mut s = self.link.state.lock();
            s.phase = NetworkPhase::Reconnecting;
            s.interruptions += 1;
            let lost = s
                .queue
                .iter()
                .filter(|(_, stream)| *stream == VIDEO)
                .count();
            s.dropped += lost as u64;
            s.queue.clear();
        }
        loop {
            let delay = self.backoff.next_delay();
            if delay.is_none() {
                self.give_up(&mut last);
            }
            if !self.wait(delay, &last) {
                return None;
            }
            if delay.is_none() {
                // The user wants to try it again.
                self.backoff.reset();
                self.backoff.next_delay();
                let mut s = self.link.state.lock();
                s.phase = NetworkPhase::Reconnecting;
                s.failed = None;
                s.attempt = self.backoff.attempt();
            }
            match Connection::open(&self.target, &self.streams, &self.link) {
                Ok(connection) => {
                    tracing::info!(attempt = self.backoff.attempt(), "stream continues");
                    let mut s = self.link.state.lock();
                    s.phase = NetworkPhase::Live;
                    s.problem = None;
                    s.attempt = 0;
                    (s.skipping, s.asked) = (true, true);
                    drop(s);
                    self.link.request_keyframe();
                    return Some(connection);
                }
                Err(_) if self.is_ending() => return None,
                Err(e) => {
                    tracing::warn!(error = %e.log_line(), "reconnecting failed");
                    last = e;
                }
            }
        }
    }

    /// The stream goes on without this server, or ends if there is no other one.
    fn give_up(&self, error: &mut Error) {
        let attempts = self.backoff.attempt();
        if attempts > 0 {
            let what = if attempts == 1 {
                "Reconnecting failed after one attempt.".to_owned()
            } else {
                format!("Reconnecting failed after {attempts} attempts.")
            };
            error.message = format!("{what} {}", error.message);
        }
        tracing::warn!(server = %self.target.address, "no further attempts to reconnect");
        let mut s = self.link.state.lock();
        s.phase = NetworkPhase::Failed;
        s.failed = Some(error.clone());
    }

    /// Waits before the next attempt, or until the user asks for one if there is no delay.
    /// Returns false when the stream ends.
    fn wait(&self, delay: Option<Duration>, error: &Error) -> bool {
        let at = delay.map(|d| Instant::now() + d);
        let mut s = self.link.state.lock();
        s.attempt = self.backoff.attempt();
        s.problem = Some(error.message.clone());
        s.retry_at = at;
        s.retry_now = false;
        while !s.cancelled && s.closing.is_none() && !s.retry_now {
            match at {
                Some(at) if self.link.changed.wait_until(&mut s, at).timed_out() => break,
                Some(_) => {}
                None => self.link.changed.wait(&mut s),
            }
        }
        s.retry_at = None;
        !s.cancelled && s.closing.is_none()
    }
}

/// Marks the first connection as established.
pub(crate) fn mark_live(link: &Link) {
    link.state.lock().phase = NetworkPhase::Live;
}

pub(crate) fn cancelled() -> Error {
    Error::new(ErrorKind::Cancelled, "Connecting was cancelled.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_double_up_to_a_limit_and_then_end() {
        let settings = ReconnectSettings {
            enabled: true,
            initial_delay_s: 2,
            max_delay_s: 10,
            max_attempts: 5,
        };
        let mut backoff = Backoff::new(settings);
        let delays: Vec<_> = std::iter::from_fn(|| backoff.next_delay())
            .map(|d| d.as_secs())
            .collect();
        assert_eq!(delays, [2, 4, 8, 10, 10]);
        assert_eq!(backoff.attempt(), 5);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Some(Duration::from_secs(2)));

        let mut off = Backoff::new(ReconnectSettings {
            enabled: false,
            ..settings
        });
        assert_eq!(off.next_delay(), None);
        // Large numbers of attempts do not overflow.
        let mut long = Backoff::new(ReconnectSettings {
            max_attempts: 1000,
            max_delay_s: 600,
            ..settings
        });
        assert_eq!(
            std::iter::from_fn(|| long.next_delay())
                .last()
                .unwrap()
                .as_secs(),
            600
        );
    }
}
