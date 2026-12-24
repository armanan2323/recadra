//! GPU work: device management, scene composition, filters, transitions, preview
//! and frame conversion.
//!
//! All drawing happens on one thread, the owner of the immediate context.

pub mod convert;
pub mod device;
pub mod effects;
pub mod preview;
pub mod readback;
pub mod renderer;
pub mod text;
pub mod texture;
pub mod yuv;

pub use convert::{FramePixels, FrameUploader};
pub use device::{AdapterInfo, Gpu, GpuVendor, list_adapters};
pub use effects::EffectChain;
pub use preview::PreviewSurface;
pub use readback::{Nv12Readback, Plane, read_pixels};
pub use renderer::{Layer, Renderer};
pub use text::{TextRenderer, list_fonts};
pub use texture::{Picture, Texture, TextureFormat};
pub use yuv::{YuvFormat, YuvSpace};
