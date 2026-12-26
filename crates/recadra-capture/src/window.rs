//! Capture of a program's window.

use recadra_core::{Error, ErrorKind, Result};
use recadra_devices::window::refresh_window;
use recadra_scenes::source::WindowSettings;
use recadra_video::{Gpu, Picture, Renderer};

use crate::{GraphicsCapture, InputStatus, VideoInput};

pub struct WindowInput {
    capture: GraphicsCapture,
    handle: isize,
    polls: u32,
    minimized: bool,
}

impl WindowInput {
    pub fn open(gpu: &Gpu, settings: &WindowSettings) -> Result<Self> {
        let target = settings
            .target
            .as_ref()
            .ok_or_else(|| Error::invalid("Choose a window to capture."))?;
        let window = recadra_devices::find_window(target, settings.matching)?;
        Self::for_handle(
            gpu,
            window.handle,
            settings.capture_cursor,
            settings.client_area_only,
        )
    }

    pub fn for_handle(gpu: &Gpu, handle: isize, cursor: bool, client_only: bool) -> Result<Self> {
        let capture = GraphicsCapture::window(gpu, handle, cursor, client_only)?;
        Ok(Self {
            capture,
            handle,
            polls: 0,
            minimized: false,
        })
    }
}

impl VideoInput for WindowInput {
    fn poll(&mut self, gpu: &Gpu, _: &Renderer) -> Result<Option<Picture>> {
        if self.capture.is_closed() {
            return Err(Error::new(ErrorKind::NotFound, "The window was closed."));
        }
        self.capture.update(gpu)?;
        // Windows sends no frames for minimized windows and no event either.
        self.polls = self.polls.wrapping_add(1);
        if self.polls.is_multiple_of(30) {
            self.minimized = refresh_window(self.handle).is_some_and(|w| w.minimized);
        }
        Ok(self.capture.picture())
    }

    fn status(&self) -> InputStatus {
        if self.minimized {
            InputStatus::Waiting {
                reason: "The window is minimized.".into(),
            }
        } else {
            self.capture.status()
        }
    }
}
