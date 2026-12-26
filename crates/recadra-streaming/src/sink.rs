//! Connects an output to a streaming server.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;

use recadra_core::{Error, Result};
use recadra_encoding::{PacketSink, StreamInfo};
use recadra_ffmpeg::Packet;
use recadra_project::ReconnectSettings;

use crate::address::{ServerAddress, StreamKey};
use crate::connection::{Backoff, Connection, Link, Target, Worker, cancelled, mark_live};

pub struct StreamSink {
    target: Target,
    reconnect: ReconnectSettings,
    link: Arc<Link>,
    worker: Option<JoinHandle<()>>,
}

impl StreamSink {
    pub fn new(address: ServerAddress, key: StreamKey, reconnect: ReconnectSettings) -> Self {
        let link = Link::new(&reconnect);
        let target = Target {
            address,
            key,
            verify_certificate: true,
        };
        Self {
            target,
            reconnect,
            link,
            worker: None,
        }
    }

    pub(crate) fn link(&self) -> Arc<Link> {
        self.link.clone()
    }

    #[cfg(test)]
    pub(crate) fn accept_any_certificate(&mut self) {
        self.target.verify_certificate = false;
    }
}

impl PacketSink for StreamSink {
    /// Connects to the server, so that a wrong address or key is reported immediately.
    fn start(&mut self, streams: Vec<StreamInfo>, keyframe: Arc<AtomicBool>) -> Result<()> {
        self.link.set_keyframe_request(keyframe);
        tracing::info!(server = %self.target.address, "connecting");
        let connection = Connection::open(&self.target, &streams, &self.link)?;
        mark_live(&self.link);
        let worker = Worker {
            link: self.link.clone(),
            target: self.target.clone(),
            streams,
            backoff: Backoff::new(self.reconnect),
        };
        let thread = std::thread::Builder::new().name("stream network".into());
        self.worker = Some(thread.spawn(move || worker.run(connection))?);
        Ok(())
    }

    fn write(&mut self, packet: Packet, stream: usize) -> Result<()> {
        if self.worker.is_none() {
            return Err(cancelled());
        }
        self.link.push(packet, stream)
    }

    fn finish(&mut self) -> Result<()> {
        self.link.close();
        match self.worker.take() {
            Some(worker) => worker
                .join()
                .map_err(|_| Error::internal("The network thread stopped.")),
            None => Ok(()),
        }
    }
}

impl Drop for StreamSink {
    fn drop(&mut self) {
        // Only has an effect when the output ended without `finish`.
        if self.worker.is_some() {
            self.link.cancel();
        }
    }
}
