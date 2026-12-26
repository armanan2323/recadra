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
    /// One for every server of the settings, in the same order.
    pub keys: Vec<StreamKey>,
    /// Which encoders work on this computer.
    pub encoders: Vec<EncoderReport>,
}

#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// All servers have accepted the stream.
    Started { servers: Vec<String> },
    /// There are no further attempts to reconnect to this server. The other one still gets
    /// the stream.
    ServerLost { server: String, error: Error },
    Ended {
        status: SessionStatus,
        servers: Vec<ServerStatus>,
        error: Option<Error>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StreamPhase {
    Idle,
    /// Encoders are being opened and the servers were not reached yet.
    Connecting,
    /// At least one server gets the stream.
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
    pub servers: Vec<ServerStatus>,
    /// Name of the encoder in use.
    pub encoder: String,
    pub output: SessionStatus,
}

/// One of the places that get the stream.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ServerStatus {
    /// Without the stream key.
    pub address: String,
    pub secure: bool,
    pub network: NetworkStatus,
}

/// Checks where the stream goes.
fn servers(request: &StreamRequest) -> Result<Vec<(ServerAddress, StreamKey)>> {
    let addresses = request.settings.servers();
    if addresses.len() != request.keys.len() {
        return Err(Error::internal("A stream key is missing."));
    }
    let servers = addresses
        .into_iter()
        .zip(&request.keys)
        .map(|((_, address), key)| Ok((ServerAddress::parse(address)?, key.clone())))
        .collect::<Result<Vec<_>>>()?;
    if let [first, second] = &servers[..]
        && first == second
    {
        return Err(Error::invalid(
            "Both servers have the same address and the same stream key. Enter the data of \
             another service or channel for the second one.",
        ));
    }
    Ok(servers)
}

struct Active {
    servers: Vec<(ServerAddress, Arc<Link>)>,
    encoder: String,
}

impl Active {
    fn status(&self) -> Vec<ServerStatus> {
        self.servers
            .iter()
            .map(|(address, link)| ServerStatus {
                address: address.to_string(),
                secure: address.is_secure(),
                network: link.status(),
            })
            .collect()
    }
}

/// Viewers see the stream as long as one server gets it.
fn overall(servers: &[ServerStatus]) -> StreamPhase {
    let any = |phase| servers.iter().any(|s| s.network.phase == phase);
    if any(NetworkPhase::Live) {
        StreamPhase::Live
    } else if any(NetworkPhase::Reconnecting) {
        StreamPhase::Reconnecting
    } else if any(NetworkPhase::Connecting) {
        StreamPhase::Connecting
    } else {
        StreamPhase::Stopping
    }
}

/// Runs one stream at a time.
pub struct Streamer {
    engine: Arc<Engine>,
    runner: Arc<Runner<Active>>,
    /// Allows cancelling while the first connections are being established.
    connecting: Mutex<Vec<Arc<Link>>>,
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
            connecting: Mutex::default(),
            on_event: Arc::new(on_event),
        }
    }

    /// Opens encoders and connects to the servers. Waits until all of them have accepted the
    /// stream, so it must not run on a thread of the user interface.
    pub fn start(&self, request: &StreamRequest) -> Result<()> {
        let settings = &request.settings;
        settings.validate()?;
        let servers = servers(request)?;
        let on_event = self.on_event.clone();
        let result = self.runner.start(
            || {
                let mut sink = StreamSink::new(servers.clone(), settings.reconnect);
                let on_lost = self.on_event.clone();
                sink.on_lost(move |server, error| {
                    let server = server.to_string();
                    on_lost(StreamEvent::ServerLost { server, error });
                });
                let links = sink.links();
                *self.connecting.lock() = links.clone();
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
                let addresses = servers.iter().map(|(address, _)| address.clone());
                let servers = addresses.zip(links).collect();
                Ok((output, Active { servers, encoder }))
            },
            |running| {
                let servers = running.data.status().into_iter().map(|s| s.address);
                let servers: Vec<_> = servers.collect();
                tracing::info!(?servers, encoder = running.data.encoder, "stream started");
                (self.on_event)(StreamEvent::Started { servers });
            },
            move |active, status, outcome| {
                let servers = active.status();
                for ServerStatus {
                    address, network, ..
                } in &servers
                {
                    tracing::info!(
                        server = address,
                        duration_ms = status.duration_ms,
                        sent_bytes = network.sent_bytes,
                        dropped = network.dropped,
                        interruptions = network.interruptions,
                        "stream ended"
                    );
                }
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
                    servers,
                    error,
                });
            },
        );
        self.connecting.lock().clear();
        result.map(|_| ())
    }

    /// Cancels connecting. Returns whether there was anything to cancel.
    fn cancel_connecting(&self) -> bool {
        let links = self.connecting.lock();
        links.iter().for_each(|link| link.cancel());
        !links.is_empty()
    }

    /// Ends the stream, or cancels connecting.
    pub fn stop(&self) -> Result<()> {
        if self.cancel_connecting() {
            return Ok(());
        }
        self.runner.stop()
    }

    /// Tries to reconnect immediately instead of waiting, also after the last attempt.
    pub fn retry_now(&self) -> Result<()> {
        for (_, link) in &self.runner.active()?.data.servers {
            link.retry_now();
        }
        Ok(())
    }

    pub fn is_idle(&self) -> bool {
        self.runner.is_idle()
    }

    /// Ends a running stream and waits until the connection is closed.
    pub fn finish(&self, timeout: Duration) -> bool {
        self.cancel_connecting();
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
                let servers = running.data.status();
                let phase = if running.is_finishing() {
                    StreamPhase::Stopping
                } else {
                    overall(&servers)
                };
                let stream = StreamStatus {
                    servers,
                    encoder: running.data.encoder.clone(),
                    output: running.output.status(),
                };
                StreamerStatus {
                    phase,
                    stream: Some(stream),
                }
            }
        })
    }
}
