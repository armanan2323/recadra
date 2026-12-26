//! Mixes all sources into tracks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded, unbounded};
use parking_lot::Mutex;
use recadra_core::thread::{MediaPriority, sleep_until};
use recadra_core::{FilterId, InputStatus, SourceId, Timestamp, now};
use recadra_devices::{AudioFlow, init_com};
use recadra_scenes::source::AUDIO_TRACKS;
use recadra_scenes::{AudioSettings, Filter, MonitorMode};
use serde::Serialize;
use ts_rs::TS;

use crate::capture::{ActiveDevice, DeviceCapture};
use crate::dsp::{Chain, PluginFactory, to_mono};
use crate::levels::{LevelReport, Meter, SourceLevel};
use crate::monitor::MonitorOutput;
use crate::timeline::{Fill, Reader, Timeline};
use crate::{BLOCK, BLOCK_NS, Planes, samples_to_ns, silence};

const TRACKS: usize = AUDIO_TRACKS as usize;

/// How far the mixer works in the past, so that every device had time to deliver.
const LATENCY_NS: i64 = 60_000_000;

/// After a longer pause, for example when the computer slept, time is skipped instead of
/// calculated afterwards.
const MAX_LAG_NS: i64 = 2_000_000_000;

/// Where the sound of a source comes from.
#[derive(Clone)]
pub enum InputOrigin {
    Device {
        flow: AudioFlow,
        device: Option<String>,
    },
    /// Written by somebody else, for example a media file.
    Stream(Arc<Timeline>),
}

impl PartialEq for InputOrigin {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Device { flow: a, device: b }, Self::Device { flow: c, device: d }) => {
                a == c && b == d
            }
            (Self::Stream(a), Self::Stream(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Desired state of one source.
#[derive(Clone)]
pub struct MixInput {
    pub id: SourceId,
    pub origin: InputOrigin,
    pub settings: AudioSettings,
    pub filters: Vec<Filter>,
}

/// Where monitored sources are played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorTarget {
    /// `None` follows the Windows default device.
    pub device: Option<String>,
}

/// 10 ms of finished sound.
#[derive(Debug)]
pub struct MixBlock {
    /// Media time of the first sample.
    pub time: Timestamp,
    /// One entry per track with one buffer per channel.
    pub tracks: Vec<Planes>,
}

/// State of a source for the user interface.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AudioInputState {
    pub source: SourceId,
    pub status: InputStatus,
    pub device: Option<ActiveDevice>,
    /// Monitoring is off, because the source captures the device that plays it.
    pub monitor_blocked: bool,
    /// Filters that do not work, with the reason.
    pub filter_problems: Vec<(FilterId, String)>,
}

/// State of the playback device for monitoring.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct MonitorState {
    pub status: InputStatus,
    pub device: Option<ActiveDevice>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MixerStats {
    pub blocks: u64,
    /// Blocks for which a live device did not deliver in time.
    pub underruns: u64,
    /// Blocks that were left out because the computer was too slow or slept.
    pub skipped: u64,
    /// Blocks that an output could not take in time.
    pub rejected: u64,
}

#[derive(Default)]
struct Board {
    levels: LevelBoard,
    inputs: Vec<AudioInputState>,
    monitor: Option<MonitorState>,
    stats: MixerStats,
}

#[derive(Default)]
struct LevelBoard {
    sources: Vec<(SourceId, Meter)>,
    tracks: Vec<Meter>,
}

enum Command {
    Inputs(Vec<MixInput>),
    Monitor(Option<MonitorTarget>),
    Subscribe(Sender<Arc<MixBlock>>),
    ReloadPlugins,
}

/// The running audio engine. Stops when it is dropped.
pub struct Mixer {
    commands: Sender<Command>,
    board: Arc<Mutex<Board>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    channels: usize,
}

impl Mixer {
    pub fn start(channels: usize, plugins: Arc<PluginFactory>) -> recadra_core::Result<Self> {
        let (commands, queue) = unbounded();
        let board = Arc::new(Mutex::new(Board::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let mut core = Core::new(channels, plugins, board.clone());
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("audio mixer".into())
            .spawn(move || {
                init_com();
                let _priority = MediaPriority::audio();
                core.run(&queue, &stopping);
            })?;
        Ok(Self {
            commands,
            board,
            stop,
            thread: Some(thread),
            channels,
        })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    fn send(&self, command: Command) {
        // Only fails when the thread ended, which happens at shutdown.
        let _ = self.commands.send(command);
    }

    /// Replaces the list of sources. Unchanged ones continue without interruption, new
    /// ones fade in and removed ones fade out within 10 ms.
    pub fn set_inputs(&self, inputs: Vec<MixInput>) {
        self.send(Command::Inputs(inputs));
    }

    /// Chooses the playback device, or turns monitoring off.
    pub fn set_monitor(&self, target: Option<MonitorTarget>) {
        self.send(Command::Monitor(target));
    }

    /// Delivers all following blocks. A receiver that does not keep up for two seconds
    /// loses blocks. Drop it to unsubscribe.
    pub fn subscribe(&self) -> Receiver<Arc<MixBlock>> {
        let (tx, rx) = bounded(200);
        self.send(Command::Subscribe(tx));
        rx
    }

    /// Creates the filters of plugins again after plugins were changed.
    pub fn reload_plugins(&self) {
        self.send(Command::ReloadPlugins);
    }

    /// Levels since the previous call.
    pub fn levels(&self) -> LevelReport {
        let mut board = self.board.lock();
        let mut report = LevelReport::default();
        for (source, meter) in &mut board.levels.sources {
            let (channels, clipped) = meter.take();
            report.sources.push(SourceLevel {
                source: source.clone(),
                channels,
                clipped,
            });
        }
        for (i, meter) in board.levels.tracks.iter_mut().enumerate() {
            let (channels, clipped) = meter.take();
            report.tracks.push(channels);
            report.clipped_tracks |= (clipped as u8) << i;
        }
        report
    }

    pub fn inputs(&self) -> Vec<AudioInputState> {
        self.board.lock().inputs.clone()
    }

    pub fn monitor(&self) -> Option<MonitorState> {
        self.board.lock().monitor.clone()
    }

    pub fn stats(&self) -> MixerStats {
        self.board.lock().stats
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Input {
    wanted: MixInput,
    capture: Option<DeviceCapture>,
    timeline: Arc<Timeline>,
    reader: Reader,
    chain: Chain,
    /// Gains at the end of the previous block.
    gain: f32,
    monitor_gain: f32,
    /// Fades out and is removed afterwards.
    leaving: bool,
    monitor_blocked: bool,
}

struct Core {
    channels: usize,
    plugins: Arc<PluginFactory>,
    board: Arc<Mutex<Board>>,
    inputs: Vec<Input>,
    monitor: Option<(MonitorTarget, MonitorOutput)>,
    outputs: Vec<Sender<Arc<MixBlock>>>,
    stats: MixerStats,
}

impl Core {
    fn new(channels: usize, plugins: Arc<PluginFactory>, board: Arc<Mutex<Board>>) -> Self {
        Self {
            channels,
            plugins,
            board,
            inputs: Vec::new(),
            monitor: None,
            outputs: Vec::new(),
            stats: MixerStats::default(),
        }
    }

    fn run(&mut self, queue: &Receiver<Command>, stop: &AtomicBool) {
        let mut next = Timestamp(now().as_ns() / BLOCK_NS * BLOCK_NS);
        while !stop.load(Ordering::Acquire) {
            while let Ok(command) = queue.try_recv() {
                self.apply(command);
            }
            let due = next.offset_ns(BLOCK_NS + self.latency());
            let late = now() - due;
            if late < 0 {
                // Wakes up regularly, so that commands never wait long.
                sleep_until(due.min(now() + Duration::from_millis(10)));
                continue;
            }
            if late > MAX_LAG_NS {
                let blocks = late / BLOCK_NS;
                tracing::warn!(blocks, "audio mixer fell behind");
                self.stats.skipped += blocks as u64;
                next = next.offset_ns(blocks * BLOCK_NS);
            }
            let block = self.render(next);
            self.deliver(block);
            next = next.offset_ns(BLOCK_NS);
        }
    }

    /// Sources that play earlier need sound from the future, so everybody waits.
    fn latency(&self) -> i64 {
        let ahead = self.inputs.iter().map(Input::ahead_ns).max().unwrap_or(0);
        LATENCY_NS + ahead.max(0)
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Inputs(wanted) => self.set_inputs(wanted),
            Command::Monitor(target) => {
                if self.monitor.as_ref().map(|(t, _)| t) != target.as_ref() {
                    self.monitor = target.map(|t| {
                        let output = MonitorOutput::open(t.device.clone(), self.channels);
                        (t, output)
                    });
                }
            }
            Command::Subscribe(sender) => self.outputs.push(sender),
            Command::ReloadPlugins => {
                for input in &mut self.inputs {
                    input.chain.remove_plugins();
                    input
                        .chain
                        .configure(&input.wanted.filters, self.channels, &*self.plugins);
                }
            }
        }
    }

    fn set_inputs(&mut self, wanted: Vec<MixInput>) {
        for input in &mut self.inputs {
            input.leaving = !wanted.iter().any(|w| input.is(w));
        }
        for new in wanted {
            let known = self.inputs.iter_mut().find(|i| !i.leaving && i.is(&new));
            let input = match known {
                Some(input) => {
                    if input.wanted.filters != new.filters {
                        input
                            .chain
                            .configure(&new.filters, self.channels, &*self.plugins);
                    }
                    input.wanted = new;
                    continue;
                }
                None => Input::open(new, self.channels, &*self.plugins),
            };
            self.inputs.push(input);
        }
    }

    /// Mixes the block that starts at `time`.
    fn render(&mut self, time: Timestamp) -> MixBlock {
        let mut tracks = vec![silence(self.channels, BLOCK); TRACKS];
        let mut monitored = silence(self.channels, BLOCK);
        let monitor_device = self
            .monitor
            .as_ref()
            .and_then(|(_, m)| m.device())
            .map(|d| d.id);
        let mut board = self.board.lock();
        let board = &mut *board;
        board
            .levels
            .sources
            .retain(|(id, _)| self.inputs.iter().any(|i| !i.leaving && i.wanted.id == *id));
        for input in &mut self.inputs {
            let settings = input.wanted.settings;
            let mut audio = silence(self.channels, BLOCK);
            let fill = input.reader.read(
                &input.timeline,
                time.offset_ns(input.ahead_ns()),
                &mut audio,
            );
            input.chain.process(&mut audio);
            if settings.mono {
                to_mono(&mut audio);
            }
            if let [left, right, ..] = &mut audio[..] {
                let (l, r) = (
                    1.0 - settings.balance.max(0.0),
                    1.0 + settings.balance.min(0.0),
                );
                left.iter_mut().for_each(|v| *v *= l);
                right.iter_mut().for_each(|v| *v *= r);
            }

            // Only microphones deliver all the time, so only they can miss data.
            let continuous = matches!(
                input.wanted.origin,
                InputOrigin::Device {
                    flow: AudioFlow::Input,
                    ..
                }
            );
            if fill != Fill::Full && continuous && input.status() == InputStatus::Live {
                self.stats.underruns += 1;
            }

            // The meter shows the level at the fader, also while the source is muted.
            if !input.leaving {
                let audible = AudioSettings {
                    muted: false,
                    ..settings
                }
                .gain();
                let id = &input.wanted.id;
                let index = board.levels.sources.iter().position(|(s, _)| s == id);
                let index = index.unwrap_or_else(|| {
                    board.levels.sources.push((id.clone(), Meter::default()));
                    board.levels.sources.len() - 1
                });
                board.levels.sources[index].1.add(&audio, audible);
            }

            input.monitor_blocked = settings.monitor != MonitorMode::Off
                && matches!(
                    input.wanted.origin,
                    InputOrigin::Device {
                        flow: AudioFlow::Output,
                        ..
                    }
                )
                && monitor_device.is_some()
                && input.device().map(|d| d.id) == monitor_device;
            let gain = if input.leaving { 0.0 } else { settings.gain() };
            let output_gain = if settings.monitor == MonitorMode::MonitorOnly {
                0.0
            } else {
                gain
            };
            let hear = settings.monitor != MonitorMode::Off && !input.monitor_blocked;
            let monitor_gain = if hear { gain } else { 0.0 };
            for (n, track) in tracks.iter_mut().enumerate() {
                if settings.tracks & 1 << n != 0 {
                    mix(track, &audio, input.gain, output_gain);
                }
            }
            mix(&mut monitored, &audio, input.monitor_gain, monitor_gain);
            (input.gain, input.monitor_gain) = (output_gain, monitor_gain);
        }
        self.inputs.retain(|i| !i.leaving);

        board.levels.tracks.resize_with(TRACKS, Meter::default);
        for (track, meter) in tracks.iter_mut().zip(&mut board.levels.tracks) {
            meter.add(track, 1.0);
            // Files cannot store louder samples.
            track
                .iter_mut()
                .flatten()
                .for_each(|v| *v = v.clamp(-1.0, 1.0));
        }
        self.stats.blocks += 1;
        board.stats = self.stats;
        board.inputs = self.inputs.iter().map(Input::state).collect();
        board.monitor = self.monitor.as_ref().map(|(_, m)| MonitorState {
            status: m.status(),
            device: m.device(),
        });
        if let Some((_, monitor)) = &self.monitor {
            monitor.set_mixer_latency(self.latency());
            monitor
                .timeline()
                .push(Some(time), BLOCK, |channel, i| monitored[channel][i]);
        }
        MixBlock { time, tracks }
    }

    fn deliver(&mut self, block: MixBlock) {
        let block = Arc::new(block);
        self.outputs
            .retain(|output| match output.try_send(block.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    self.stats.rejected += 1;
                    true
                }
                Err(TrySendError::Disconnected(_)) => false,
            });
    }
}

/// Adds `audio` while the gain moves from `from` to `to`, which avoids clicks.
fn mix(target: &mut Planes, audio: &Planes, from: f32, to: f32) {
    if from == 0.0 && to == 0.0 {
        return;
    }
    for (out, plane) in target.iter_mut().zip(audio) {
        let step = (to - from) / plane.len() as f32;
        for (i, (o, v)) in out.iter_mut().zip(plane).enumerate() {
            *o += v * (from + step * (i + 1) as f32);
        }
    }
}

impl Input {
    fn open(wanted: MixInput, channels: usize, plugins: &PluginFactory) -> Self {
        let (capture, timeline) = match &wanted.origin {
            InputOrigin::Device { flow, device } => {
                let capture = DeviceCapture::open(*flow, device.clone(), channels);
                let timeline = capture.timeline().clone();
                (Some(capture), timeline)
            }
            InputOrigin::Stream(timeline) => (None, timeline.clone()),
        };
        let mut chain = Chain::default();
        chain.configure(&wanted.filters, channels, plugins);
        Self {
            wanted,
            capture,
            timeline,
            reader: Reader::default(),
            chain,
            gain: 0.0,
            monitor_gain: 0.0,
            leaving: false,
            monitor_blocked: false,
        }
    }

    fn is(&self, wanted: &MixInput) -> bool {
        self.wanted.id == wanted.id && self.wanted.origin == wanted.origin
    }

    /// How far beyond the block's time this input has to read.
    fn ahead_ns(&self) -> i64 {
        samples_to_ns(self.chain.latency() as f64) as i64
            - self.wanted.settings.sync_offset_ms as i64 * 1_000_000
    }

    fn device(&self) -> Option<ActiveDevice> {
        self.capture.as_ref().and_then(DeviceCapture::device)
    }

    fn status(&self) -> InputStatus {
        self.capture
            .as_ref()
            .map_or(InputStatus::Live, DeviceCapture::status)
    }

    fn state(&self) -> AudioInputState {
        AudioInputState {
            source: self.wanted.id.clone(),
            status: self.status(),
            device: self.device(),
            monitor_blocked: self.monitor_blocked,
            filter_problems: self.chain.problems().to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recadra_scenes::FilterKind;
    use recadra_scenes::filter::{Gain, NoiseSuppression};

    const T0: i64 = 5_000_000_000_000;

    fn core(channels: usize) -> Core {
        let plugins: Arc<PluginFactory> =
            Arc::new(|_, _| Err(recadra_core::Error::not_found("no plugins")));
        Core::new(channels, plugins, Arc::default())
    }

    /// A source with a constant level per channel, available for one second.
    fn constant(values: &'static [f32]) -> Arc<Timeline> {
        let timeline = Arc::new(Timeline::new(values.len()));
        for i in 0..100 {
            timeline.push(Some(at(i)), BLOCK, |c, _| values[c]);
        }
        timeline
    }

    fn at(block: i64) -> Timestamp {
        Timestamp(T0 + block * BLOCK_NS)
    }

    fn input(id: &str, timeline: &Arc<Timeline>, settings: AudioSettings) -> MixInput {
        MixInput {
            id: SourceId::from(id),
            origin: InputOrigin::Stream(timeline.clone()),
            settings,
            filters: vec![],
        }
    }

    #[track_caller]
    fn near(value: f32, want: f32) {
        assert!((value - want).abs() < 0.002, "{value} instead of {want}");
    }

    #[test]
    fn sources_are_added_and_routed_to_tracks() {
        let mut core = core(2);
        let (a, b) = (constant(&[0.1, 0.2]), constant(&[0.3, 0.3]));
        core.set_inputs(vec![
            input(
                "a",
                &a,
                AudioSettings {
                    tracks: 0b01,
                    ..Default::default()
                },
            ),
            input(
                "b",
                &b,
                AudioSettings {
                    tracks: 0b11,
                    volume_db: -6.0206,
                    ..Default::default()
                },
            ),
        ]);
        // The first block fades in.
        let first = core.render(at(1));
        assert!(first.tracks[0][0][0] < 0.01 && first.tracks[0][0][BLOCK - 1] > 0.2);
        let block = core.render(at(2));
        near(block.tracks[0][0][100], 0.25);
        near(block.tracks[0][1][100], 0.35);
        near(block.tracks[1][0][100], 0.15);
        assert_eq!(block.tracks[2][0][100], 0.0);
        assert_eq!(block.time, at(2));
    }

    #[test]
    fn mute_balance_and_mono_work() {
        let mut core = core(2);
        let a = constant(&[0.2, 0.6]);
        let mut run = |settings| {
            core.set_inputs(vec![input("a", &a, settings)]);
            core.render(at(3));
            let block = core.render(at(4));
            (block.tracks[0][0][50], block.tracks[0][1][50])
        };
        let base = AudioSettings::default();
        let (l, r) = run(AudioSettings {
            balance: 0.5,
            ..base
        });
        near(l, 0.1);
        near(r, 0.6);
        let (l, r) = run(AudioSettings { mono: true, ..base });
        near(l, 0.4);
        near(r, 0.4);
        assert_eq!(
            run(AudioSettings {
                muted: true,
                ..base
            }),
            (0.0, 0.0)
        );
        assert_eq!(
            run(AudioSettings {
                monitor: MonitorMode::MonitorOnly,
                ..base
            }),
            (0.0, 0.0)
        );
        let (l, _) = run(AudioSettings {
            monitor: MonitorMode::MonitorAndOutput,
            ..base
        });
        near(l, 0.2);
    }

    #[test]
    fn muted_sources_still_show_their_level() {
        let mut core = core(1);
        let a = constant(&[0.5]);
        core.set_inputs(vec![input(
            "a",
            &a,
            AudioSettings {
                muted: true,
                ..Default::default()
            },
        )]);
        core.render(at(1));
        let mut board = core.board.lock();
        let (levels, clipped) = board.levels.sources[0].1.take();
        assert!((levels[0].peak + 6.02).abs() < 0.1 && !clipped);
        assert_eq!(board.levels.tracks[0].take().0[0].peak, -100.0);
    }

    #[test]
    fn loud_mixes_are_limited_and_reported() {
        let mut core = core(1);
        let a = constant(&[0.8]);
        core.set_inputs(vec![
            input("a", &a, AudioSettings::default()),
            input("b", &a, AudioSettings::default()),
        ]);
        core.render(at(1));
        let block = core.render(at(2));
        assert_eq!(block.tracks[0][0][10], 1.0);
        assert!(core.board.lock().levels.tracks[0].take().1);
    }

    /// A single click at a known time.
    fn click(ms: i64) -> Arc<Timeline> {
        let timeline = Arc::new(Timeline::new(1));
        for i in 0..100 {
            timeline.push(Some(at(i)), BLOCK, |_, s| {
                if i * 10 == ms && s == 0 { 0.9 } else { 0.0 }
            });
        }
        timeline
    }

    fn find_click(core: &mut Core) -> Option<i64> {
        (0..90).find_map(|b| {
            let block = core.render(at(b));
            let plane = &block.tracks[0][0];
            plane
                .iter()
                .position(|v| *v > 0.4)
                .map(|i| b * 480 + i as i64)
        })
    }

    #[test]
    fn the_sync_offset_moves_sound_exactly() {
        for (offset, want) in [(0, 200), (150, 350), (-150, 50)] {
            let mut core = core(1);
            let settings = AudioSettings {
                sync_offset_ms: offset,
                ..Default::default()
            };
            core.set_inputs(vec![input("a", &click(200), settings)]);
            assert_eq!(find_click(&mut core), Some(want * 48), "offset {offset}");
            let extra = if offset < 0 { 150_000_000 } else { 0 };
            assert_eq!(core.latency(), LATENCY_NS + extra);
        }
    }

    #[test]
    fn filter_delay_is_compensated() {
        let mut core = core(1);
        let mut source = input("a", &click(300), AudioSettings::default());
        source.filters = vec![Filter {
            id: FilterId::from("f"),
            name: String::new(),
            enabled: true,
            kind: FilterKind::NoiseSuppression(NoiseSuppression { strength: 0.0 }),
        }];
        core.set_inputs(vec![source]);
        assert_eq!(find_click(&mut core), Some(300 * 48));
        assert_eq!(core.latency(), LATENCY_NS + BLOCK_NS);
    }

    #[test]
    fn removed_sources_fade_out() {
        let mut core = core(1);
        let a = constant(&[0.5]);
        core.set_inputs(vec![input("a", &a, AudioSettings::default())]);
        core.render(at(1));
        core.render(at(2));
        core.set_inputs(vec![]);
        let block = core.render(at(3));
        assert!(block.tracks[0][0][0] > 0.49 && block.tracks[0][0][BLOCK - 1] < 0.01);
        assert!(core.inputs.is_empty());
        assert!(core.board.lock().inputs.is_empty());
    }

    #[test]
    fn changing_a_filter_does_not_restart_the_source() {
        let mut core = core(1);
        let a = constant(&[0.5]);
        let mut source = input("a", &a, AudioSettings::default());
        core.set_inputs(vec![source.clone()]);
        core.render(at(1));
        core.render(at(2));
        source.filters = vec![Filter {
            id: FilterId::from("g"),
            name: String::new(),
            enabled: true,
            kind: FilterKind::Gain(Gain { db: -6.0206 }),
        }];
        core.set_inputs(vec![source]);
        let block = core.render(at(3));
        near(block.tracks[0][0][BLOCK - 1], 0.25);
        assert_eq!(core.inputs.len(), 1);
    }

    #[test]
    fn the_thread_delivers_continuous_blocks() {
        let plugins: Arc<PluginFactory> = Arc::new(|_, _| Err(recadra_core::Error::not_found("")));
        let mixer = Mixer::start(2, plugins).unwrap();
        let blocks = mixer.subscribe();
        let first = blocks.recv_timeout(Duration::from_secs(2)).unwrap();
        for i in 1..20 {
            let block = blocks.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(block.time, first.time.offset_ns(i * BLOCK_NS));
        }
        let age = now() - first.time;
        assert!(age > LATENCY_NS, "{age}");
        assert!(mixer.stats().blocks >= 20 && mixer.stats().skipped == 0);
        assert_eq!(mixer.levels().tracks.len(), TRACKS);
    }
}
