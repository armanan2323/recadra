//! Connects an output to streaming servers.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;

use recadra_core::{Error, ErrorKind, Result};
use recadra_encoding::{PacketSink, StreamInfo};
use recadra_ffmpeg::Packet;
use recadra_project::ReconnectSettings;

use crate::address::{ServerAddress, StreamKey};
use crate::connection::{Backoff, Connection, Link, Target, Worker, cancelled, mark_live};

/// Sends the same stream to one or several servers. Each has a queue and a network thread of
/// its own, so that a slow or interrupted connection does not disturb the others.
pub struct StreamSink {
    reconnect: ReconnectSettings,
    destinations: Vec<Destination>,
    on_lost: Box<OnLost>,
}

/// Gets the address of a server that was given up while another one still gets the stream.
type OnLost = dyn Fn(&ServerAddress, Error) + Send + Sync;

struct Destination {
    target: Target,
    link: Arc<Link>,
    worker: Option<JoinHandle<()>>,
    /// It was given up, and this was reported.
    lost: bool,
}

impl StreamSink {
    pub fn new(servers: Vec<(ServerAddress, StreamKey)>, reconnect: ReconnectSettings) -> Self {
        let destination = |(address, key)| Destination {
            target: Target {
                address,
                key,
                verify_certificate: true,
            },
            link: Link::new(&reconnect),
            worker: None,
            lost: false,
        };
        Self {
            reconnect,
            destinations: servers.into_iter().map(destination).collect(),
            on_lost: Box::new(|_, _| {}),
        }
    }

    pub(crate) fn on_lost(
        &mut self,
        report: impl Fn(&ServerAddress, Error) + Send + Sync + 'static,
    ) {
        self.on_lost = Box::new(report);
    }

    pub(crate) fn links(&self) -> Vec<Arc<Link>> {
        self.destinations.iter().map(|d| d.link.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn accept_any_certificate(&mut self) {
        for destination in &mut self.destinations {
            destination.target.verify_certificate = false;
        }
    }

    /// Connects to all servers at the same time. When one refuses, the others are not waited
    /// for, because the stream starts everywhere or nowhere.
    fn connect(&self, streams: &[StreamInfo]) -> Result<Vec<Connection>> {
        let connect = |destination: &Destination| {
            tracing::info!(server = %destination.target.address, "connecting");
            let result = Connection::open(&destination.target, streams, &destination.link);
            if result.is_err() {
                self.destinations.iter().for_each(|d| d.link.cancel());
            }
            result
        };
        let results: Vec<_> = std::thread::scope(|scope| {
            let work: Vec<_> = self
                .destinations
                .iter()
                .map(|d| scope.spawn(|| connect(d)))
                .collect();
            work.into_iter()
                .map(|w| w.join().unwrap_or_else(|_| Err(stopped())))
                .collect()
        });
        let mut connections = Vec::new();
        let mut problem: Option<Error> = None;
        for (result, destination) in results.into_iter().zip(&self.destinations) {
            match result {
                Ok(connection) => connections.push(connection),
                // The others were only cancelled because of the first problem.
                Err(e) if problem.as_ref().is_none_or(is_cancelled) => {
                    problem = Some(self.name(e, destination));
                }
                Err(_) => {}
            }
        }
        problem.map_or(Ok(connections), Err)
    }

    /// Says which server has a problem if there are several.
    fn name(&self, error: Error, destination: &Destination) -> Error {
        if self.destinations.len() == 1 || is_cancelled(&error) {
            return error;
        }
        Error {
            message: format!("{}: {}", destination.target.address, error.message),
            ..error
        }
    }
}

fn is_cancelled(error: &Error) -> bool {
    error.kind == ErrorKind::Cancelled
}

fn stopped() -> Error {
    Error::internal("The network thread stopped.")
}

impl PacketSink for StreamSink {
    /// Connects to the servers, so that a wrong address or key is reported immediately.
    fn start(&mut self, streams: Vec<StreamInfo>, keyframe: Arc<AtomicBool>) -> Result<()> {
        for destination in &self.destinations {
            destination.link.set_keyframe_request(keyframe.clone());
        }
        let connections = self.connect(&streams)?;
        let streams = Arc::new(streams);
        for (destination, connection) in self.destinations.iter_mut().zip(connections) {
            mark_live(&destination.link);
            let worker = Worker {
                link: destination.link.clone(),
                target: destination.target.clone(),
                streams: streams.clone(),
                backoff: Backoff::new(self.reconnect),
            };
            let thread = std::thread::Builder::new().name("stream network".into());
            destination.worker = Some(thread.spawn(move || worker.run(connection))?);
        }
        Ok(())
    }

    /// Fails when no server gets the stream any more.
    fn write(&mut self, packet: Packet, stream: usize) -> Result<()> {
        let servers = self.destinations.len();
        let mut problems = Vec::new();
        for destination in &mut self.destinations {
            if destination.worker.is_none() {
                return Err(cancelled());
            }
            // The clone shares the data.
            match destination.link.push(packet.try_clone()?, stream) {
                Ok(()) => destination.lost = false,
                Err(e) => problems.push((destination, e)),
            }
        }
        if problems.len() == servers {
            return Err(problems.swap_remove(0).1);
        }
        for (destination, error) in problems {
            if !std::mem::replace(&mut destination.lost, true) {
                (self.on_lost)(&destination.target.address, error);
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        // All of them say goodbye at the same time.
        self.destinations.iter().for_each(|d| d.link.close());
        let mut result = Ok(());
        for worker in self.destinations.iter_mut().filter_map(|d| d.worker.take()) {
            result = result.and(worker.join().map_err(|_| stopped()));
        }
        result
    }
}

impl Drop for StreamSink {
    fn drop(&mut self) {
        // Only has an effect when the output ended without `finish`.
        for destination in self.destinations.iter().filter(|d| d.worker.is_some()) {
            destination.link.cancel();
        }
    }
}
