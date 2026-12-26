//! Plugins as WebAssembly modules.
//!
//! A plugin runs in an interpreter with limits for memory and computing time. It can only
//! work with the sound of the sources it was added to. There is no access to files, the
//! network, the clock, other sources or stream keys. When a plugin fails, it is switched
//! off and the sound passes through unchanged. `docs/PLUGINS.md` describes the interface.

mod host;
mod manifest;
mod sandbox;

pub use host::{PluginHost, PluginInfo};
pub use manifest::{API_VERSION, PluginKind, PluginManifest, PluginParam, PluginPermission};
