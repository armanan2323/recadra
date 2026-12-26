//! Writes an output into a file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use recadra_core::{APP_NAME, APP_VERSION, Context, Error, ErrorKind, Result};
use recadra_diagnostics::free_disk_space;
use recadra_ffmpeg::{Muxer, Packet};
use recadra_project::profile::Container;

use crate::session::{PacketSink, StreamInfo};

/// Interval for looking at the file size and the free space.
const CHECK: Duration = Duration::from_secs(2);

/// Free space at which to warn and to stop.
#[derive(Debug, Clone, Copy)]
pub struct DiskLimits {
    pub warn_mb: u64,
    pub stop_mb: u64,
}

#[derive(Debug, Clone)]
pub struct FileSinkConfig {
    pub path: PathBuf,
    pub container: Container,
    pub limits: DiskLimits,
}

/// Live information about a file that is being written.
#[derive(Debug, Default)]
pub struct FileState {
    pub bytes: AtomicU64,
    pub free_bytes: AtomicU64,
    pub low_space: AtomicBool,
}

/// Options that keep files playable when the program or the computer stops suddenly. Every
/// second a section of the file is completed and handed to Windows, so nothing older waits
/// in memory.
fn container_options(container: Container) -> Vec<(String, String)> {
    let options: &[(&str, &str)] = match container {
        Container::Mkv => &[("cluster_time_limit", "1000"), ("flush_packets", "1")],
        // Written in fragments and turned into a normal file at the end.
        Container::Mp4 | Container::Mov => &[
            ("movflags", "+hybrid_fragmented+delay_moov"),
            ("frag_duration", "1000000"),
            ("flush_packets", "1"),
        ],
    };
    options
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub struct FileSink {
    config: FileSinkConfig,
    muxer: Option<Muxer>,
    state: Arc<FileState>,
    next_check: Instant,
}

impl FileSink {
    pub fn new(config: FileSinkConfig) -> Self {
        Self {
            config,
            muxer: None,
            state: Arc::default(),
            next_check: Instant::now(),
        }
    }

    pub fn state(&self) -> Arc<FileState> {
        self.state.clone()
    }

    fn check_disk(&mut self) -> Result<()> {
        let folder = self.config.path.parent().unwrap_or(Path::new(""));
        let free = match free_disk_space(folder) {
            Ok(free) => free,
            Err(e) => {
                // Writing reports real problems. Some network drives have no such value.
                tracing::debug!(error = %e.log_line(), "free space is unknown");
                return Ok(());
            }
        };
        self.state.free_bytes.store(free, Ordering::Relaxed);
        let limits = self.config.limits;
        self.state
            .low_space
            .store(free < limits.warn_mb << 20, Ordering::Relaxed);
        if free < limits.stop_mb << 20 {
            return Err(Error::new(
                ErrorKind::DiskFull,
                "The disk is almost full. Recording was stopped to keep the file intact.",
            )
            .with_detail(format!("{} MB free", free >> 20)));
        }
        Ok(())
    }

    /// Creates the file with all of its streams.
    pub(crate) fn open(&mut self, streams: &[StreamInfo]) -> Result<()> {
        if self.config.path.exists() {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "The recording file already exists.",
            ));
        }
        if let Some(folder) = self.config.path.parent() {
            std::fs::create_dir_all(folder).context(
                "The recording folder could not be created. Check the path in Settings.",
            )?;
        }
        self.check_disk()?;
        let mut muxer = Muxer::to_file(&self.config.path, self.config.container.muxer())?;
        for stream in streams {
            muxer.add_stream(&stream.params, &stream.label)?;
        }
        muxer.set_metadata("encoding_tool", &format!("{APP_NAME} {APP_VERSION}"))?;
        muxer.write_header(&[], &container_options(self.config.container))?;
        self.muxer = Some(muxer);
        Ok(())
    }
}

impl PacketSink for FileSink {
    fn start(&mut self, streams: Vec<StreamInfo>, _: Arc<AtomicBool>) -> Result<()> {
        self.open(&streams)
    }

    fn write(&mut self, packet: Packet, stream: usize) -> Result<()> {
        if Instant::now() >= self.next_check {
            self.next_check = Instant::now() + CHECK;
            if let Ok(info) = std::fs::metadata(&self.config.path) {
                self.state.bytes.store(info.len(), Ordering::Relaxed);
            }
            self.check_disk()?;
        }
        match &mut self.muxer {
            Some(muxer) => muxer.write(packet, stream),
            None => Err(Error::state("The file is not open.")),
        }
    }

    fn finish(&mut self) -> Result<()> {
        let result = self.muxer.take().map_or(Ok(()), Muxer::finish);
        if let Ok(info) = std::fs::metadata(&self.config.path) {
            self.state.bytes.store(info.len(), Ordering::Relaxed);
        }
        result
    }
}
