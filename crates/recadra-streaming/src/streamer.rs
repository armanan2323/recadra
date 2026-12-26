//! Starts and stops streams.

use std::sync::Arc;

use parking_lot::Mutex;
use recadra_core::{Error, ErrorKind, Result};
use recadra_encoding::detect::candidates;
use recadra_encoding::{EncoderReport, Outcome, Purpose, SessionStatus, find_encoder};
use recadra_engine::runner::{Runner, Slot};
use recadra_engine::{AudioSpec, Engine, OutputRequest};
use recadra_project::{AudioCodec, StreamSettings};
use serde::Serialize;
use std::time::Duration;
use ts_rs::TS;

use crate::address::{ServerAddress, StreamKey};
use crate::connection::{Link, NetworkPhase, NetworkStatus};
use crate::sink::StreamSink;

pub struct StreamRequest {
    pub settings: StreamSettings,
    pub key: StreamKey,
    /// Which encoders work on this computer.
    pub encoders: Vec<EncoderReport>,
}

#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// The server accepted the stream.
    Started { server: String },
    Ended {
        status: SessionStatus,
        network: NetworkStatus,
        error: Option<Error>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StreamPhase {
    Idle,
    /// Encoders are being opened and the server was not reached yet.
    Connecting,
    Live,
    Reconnecting,
    /// The end is being sent.
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StreamerStatus {
    pub phase: StreamPhase,
    pub stream: Option<StreamStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StreamStatus {
    /// Address without the stream key.
    pub server: String,
    pub secure: bool,
    /// Name of the encoder in use.
    pub encoder: String,
    pub output: SessionStatus,
    pub network: NetworkStatus,
}

struct Active {
    address: ServerAddress,
    encoder: String,
    link: Arc<Link>,
}

/// Runs one stream at a time.
pub struct Streamer {
    engine: Arc<Engine>,
    runner: Arc<Runner<Active>>,
    /// Allows cancelling while the first connection is being established.
    connecting: Mutex<Option<Arc<Link>>>,
    on_event: Arc<dyn Fn(StreamEvent) + Send + Sync>,
}

impl Streamer {
    /// `on_event` is called from different threads.
    pub fn new(
        engine: Arc<Engine>,
        on_event: impl Fn(StreamEvent) + Send + Sync + 'static,
    ) -> Self {
        Self {
            engine,
            runner: Runner::new("stream"),
            connecting: Mutex::new(None),
            on_event: Arc::new(on_event),
        }
    }

    /// Opens encoders and connects to the server. Waits until the server has accepted the
    /// stream, so it must not run on a thread of the user interface.
    pub fn start(&self, request: &StreamRequest) -> Result<()> {
        let settings = &request.settings;
        settings.validate()?;
        let address = ServerAddress::parse(&settings.server)?;
        let on_event = self.on_event.clone();
        let result = self.runner.start(
            || {
                let sink =
                    StreamSink::new(address.clone(), request.key.clone(), settings.reconnect);
                let link = sink.link();
                *self.connecting.lock() = Some(link.clone());
                let output = self.engine.start_output(
                    OutputRequest {
                        name: "stream",
                        size: settings.size,
                        audio: Some(AudioSpec {
                            codec: AudioCodec::Aac,
                            kbps: settings.audio_kbps,
                            tracks: vec![settings.audio_track as usize],
                        }),
                        sink: Box::new(sink),
                        on_end: Box::new(|_| {}),
                    },
                    |format| {
                        candidates(
                            &request.encoders,
                            &settings.video,
                            format,
                            Purpose::Streaming,
                        )
                    },
                )?;
                let encoder = output.status().encoder;
                let encoder = find_encoder(&encoder).map_or(encoder, |e| e.name.into());
                Ok((
                    output,
                    Active {
                        address: address.clone(),
                        encoder,
                        link,
                    },
                ))
            },
            |running| {
                let server = running.data.address.to_string();
                tracing::info!(server, encoder = running.data.encoder, "stream started");
                (self.on_event)(StreamEvent::Started { server });
            },
            move |active, status, outcome| {
                let network = active.link.status();
                tracing::info!(
                    duration_ms = status.duration_ms,
                    sent_bytes = network.sent_bytes,
                    dropped = network.dropped,
                    interruptions = network.interruptions,
                    "stream ended"
                );
                let error = match outcome {
                    Outcome::Complete => None,
                    Outcome::Failed(e) if e.kind == ErrorKind::Cancelled => None,
                    Outcome::Failed(e) => {
                        tracing::error!(error = %e.log_line(), "stream failed");
                        Some(e)
                    }
                };
                on_event(StreamEvent::Ended {
                    status: status.clone(),
                    network,
                    error,
                });
            },
        );
        *self.connecting.lock() = None;
        result.map(|_| ())
    }

    /// Ends the stream, or cancels connecting.
    pub fn stop(&self) -> Result<()> {
        if let Some(link) = &*self.connecting.lock() {
            link.cancel();
            return Ok(());
        }
        self.runner.stop()
    }

    /// Tries to reconnect immediately instead of waiting.
    pub fn retry_now(&self) -> Result<()> {
        self.runner.active()?.data.link.retry_now();
        Ok(())
    }

    pub fn is_idle(&self) -> bool {
        self.runner.is_idle()
    }

    /// Ends a running stream and waits until the connection is closed.
    pub fn finish(&self, timeout: Duration) -> bool {
        if let Some(link) = &*self.connecting.lock() {
            link.cancel();
        }
        self.runner.finish(timeout)
    }

    pub fn status(&self) -> StreamerStatus {
        self.runner.with(|slot| match slot {
            Slot::Idle => StreamerStatus {
                phase: StreamPhase::Idle,
                stream: None,
            },
            Slot::Starting => StreamerStatus {
                phase: StreamPhase::Connecting,
                stream: None,
            },
            Slot::Active(running) => {
                let Active {
                    address,
                    encoder,
                    link,
                } = &*running.data;
                let network = link.status();
                let phase = match network.phase {
                    _ if running.is_finishing() => StreamPhase::Stopping,
                    NetworkPhase::Connecting => StreamPhase::Connecting,
                    NetworkPhase::Live => StreamPhase::Live,
                    NetworkPhase::Reconnecting => StreamPhase::Reconnecting,
                    NetworkPhase::Closed => StreamPhase::Stopping,
                };
                let stream = StreamStatus {
                    server: address.to_string(),
                    secure: address.is_secure(),
                    encoder: encoder.clone(),
                    output: running.output.status(),
                    network,
                };
                StreamerStatus {
                    phase,
                    stream: Some(stream),
                }
            }
        })
    }
}
