//! Video inputs.
//!
//! Every input implements [`VideoInput`]: the graphics thread polls it once per
//! output frame and gets the newest picture. Opening an input can take a while, so
//! the `open` functions may run on another thread.

pub mod browser;
pub mod camera;
pub mod duplication;
pub mod game;
pub mod image;
pub mod wgc;
pub mod window;

use std::path::Path;

use recadra_core::Result;
use recadra_scenes::CaptureMethod;
use recadra_scenes::source::{DisplaySettings, SourceKind};
use recadra_video::{Gpu, Picture, Renderer};

pub use recadra_core::InputStatus;

pub use browser::BrowserInput;
pub use camera::CameraInput;
pub use duplication::DuplicationInput;
pub use game::GameInput;
pub use image::ImageInput;
pub use wgc::GraphicsCapture;
pub use window::WindowInput;

/// A source of pictures.
pub trait VideoInput: Send {
    /// Returns the newest picture, or `None` while there is none.
    ///
    /// Called on the graphics thread once per output frame, so it must not block.
    /// An error means that the input is finished and has to be opened again.
    fn poll(&mut self, gpu: &Gpu, renderer: &Renderer) -> Result<Option<Picture>>;

    fn status(&self) -> InputStatus;

    /// Takes over new settings while it goes on. Returns false if the input has to be opened
    /// again for them.
    fn update(&mut self, _kind: &SourceKind) -> bool {
        false
    }

    /// The source is not shown any more, but stays open. The next `poll` means that it is
    /// shown again.
    fn hide(&mut self) {}
}

/// Opens a display with the requested method.
pub fn open_display(gpu: &Gpu, settings: &DisplaySettings) -> Result<Box<dyn VideoInput>> {
    let display = recadra_devices::find_display(&settings.display_id)?;
    let cursor = settings.capture_cursor;
    let modern = || GraphicsCapture::display(gpu, &display, cursor);
    let classic = || DuplicationInput::open(gpu, &display, cursor);
    Ok(match settings.method {
        CaptureMethod::GraphicsCapture => Box::new(modern()?),
        CaptureMethod::DesktopDuplication => Box::new(classic()?),
        CaptureMethod::Auto => match modern() {
            Ok(input) => Box::new(input),
            Err(e) => {
                tracing::warn!(error = %e.log_line(), "falling back to desktop duplication");
                Box::new(classic()?)
            }
        },
    })
}

/// Opens the input for a source, or returns `None` for source types that are not
/// handled by this crate. Web pages keep their data in the folder `browser_data`.
pub fn open_input(
    gpu: &Gpu,
    kind: &SourceKind,
    browser_data: &Path,
) -> Option<Result<Box<dyn VideoInput>>> {
    fn boxed<T: VideoInput + 'static>(input: Result<T>) -> Result<Box<dyn VideoInput>> {
        input.map(|i| Box::new(i) as Box<dyn VideoInput>)
    }
    Some(match kind {
        SourceKind::Display(s) => open_display(gpu, s),
        SourceKind::Window(s) => boxed(WindowInput::open(gpu, s)),
        SourceKind::Game(s) => boxed(Ok(GameInput::new(s))),
        SourceKind::Camera(s) => boxed(Ok(CameraInput::open(s))),
        SourceKind::Image(s) => boxed(ImageInput::open(Path::new(&s.path))),
        SourceKind::Browser(s) => boxed(BrowserInput::open(gpu, s, browser_data.into())),
        _ => return None,
    })
}
