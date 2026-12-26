//! Discovery of capture devices.
//!
//! Listing devices never starts a capture. Lookups accept ids saved in a project
//! and report a clear error when the device is gone, so sources can wait for it to
//! come back.

pub mod audio;
pub mod camera;
pub mod com;
pub mod display;
pub mod window;

pub use audio::{
    AudioDeviceEvent, AudioDeviceInfo, AudioDeviceWatcher, AudioFlow, list_audio_devices,
    open_audio_device,
};
pub use camera::{CameraInfo, camera_formats, list_cameras};
pub use com::init_com;
pub use display::{DisplayCard, DisplayInfo, display_cards, find_display, list_displays};
pub use window::{WindowInfo, find_window, fullscreen_window, list_windows};
