//! Live streaming over RTMP and RTMPS.
//!
//! [`Streamer`] starts and stops streams. Encoded packets go through a queue of limited
//! length to a network thread, which also reconnects after interruptions. A stream can go to
//! two servers, each with a queue and a thread of its own.

mod address;
mod connection;
mod explain;
mod secrets;
mod sink;
mod streamer;
#[cfg(test)]
mod tests;

pub use address::{ServerAddress, StreamKey, StreamService};
pub use connection::{Backoff, NetworkPhase, NetworkStatus};
pub use secrets::{CredentialManager, SecretStore, former_key_name, key_name};
pub use sink::StreamSink;
pub use streamer::{
    ServerStatus, StreamEvent, StreamPhase, StreamRequest, StreamStatus, Streamer, StreamerStatus,
};
