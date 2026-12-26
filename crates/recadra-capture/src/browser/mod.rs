//! Web pages through WebView2, the browser that belongs to Windows.
//!
//! A page draws into a visual that no window shows. The visual is captured like a window,
//! which keeps the transparency and does not depend on the window of the program. Each page
//! has a thread of its own, because WebView2 needs one that handles window messages. The
//! graphics thread only takes the finished pictures.

mod host;
mod rules;

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use recadra_core::{Error, InputStatus, Result};
use recadra_scenes::SourceKind;
use recadra_scenes::source::BrowserSettings;
use recadra_video::{Gpu, Picture, Renderer};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::{GraphicsCapture, VideoInput};

/// What the program wants from the thread of the page.
#[derive(Clone)]
struct Wanted {
    settings: BrowserSettings,
    visible: bool,
    /// How often the page was shown. A page that is hidden only for a moment may never notice
    /// it, but still has to start a new capture.
    shows: u32,
    closed: bool,
}

/// What the page has to show.
#[derive(Default)]
struct Shown {
    status: InputStatus,
    /// A new capture that replaces the one before.
    capture: Option<GraphicsCapture>,
    /// The thread ended with this error.
    failed: Option<Error>,
}

struct Shared {
    wanted: Mutex<Wanted>,
    shown: Mutex<Shown>,
    /// The window that gets a message after every change, while there is one.
    window: Mutex<Option<isize>>,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut self.wanted.lock());
        if let Some(window) = *self.window.lock() {
            // SAFETY: the window exists as long as its handle is stored here.
            let _ =
                unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// A web page. It is closed when this value is dropped.
pub struct BrowserInput {
    shared: Arc<Shared>,
    capture: Option<GraphicsCapture>,
    /// Takes over as soon as it has a picture.
    next: Option<GraphicsCapture>,
    visible: bool,
    /// The capture still has pictures from before the page was hidden, so it is not used
    /// again. The last picture stays until there is a new capture.
    stale: bool,
}

impl BrowserInput {
    /// Starts to load a page. `data` is the folder for cookies and the cache of all pages.
    pub fn open(gpu: &Gpu, settings: &BrowserSettings, data: PathBuf) -> Result<Self> {
        if settings.url.trim().is_empty() {
            return Err(Error::invalid("Enter the address of a page."));
        }
        let shared = Arc::new(Shared {
            wanted: Mutex::new(Wanted {
                settings: settings.clone(),
                visible: false,
                shows: 0,
                closed: false,
            }),
            shown: Mutex::default(),
            window: Mutex::default(),
        });
        let (worker, gpu) = (shared.clone(), gpu.clone());
        std::thread::Builder::new()
            .name("web page".into())
            .spawn(move || {
                if let Err(e) = host::run(&worker, &gpu, &data)
                    && !worker.wanted.lock().closed
                {
                    worker.shown.lock().failed = Some(e);
                }
            })?;
        Ok(Self {
            shared,
            capture: None,
            next: None,
            visible: false,
            stale: false,
        })
    }
}

impl VideoInput for BrowserInput {
    fn poll(&mut self, gpu: &Gpu, _: &Renderer) -> Result<Option<Picture>> {
        if !self.visible {
            self.visible = true;
            self.shared.change(|w| {
                w.visible = true;
                w.shows = w.shows.wrapping_add(1);
            });
        }
        {
            let mut shown = self.shared.shown.lock();
            if let Some(e) = shown.failed.take() {
                return Err(e);
            }
            if let Some(new) = shown.capture.take() {
                self.next = Some(new);
            }
            // While a page is loading, the one before stays as it was.
            if shown.status != InputStatus::Live {
                return Ok(None);
            }
        }
        if let Some(next) = &mut self.next {
            if next.update(gpu)? {
                self.capture = self.next.take();
                self.stale = false;
            }
        } else if let Some(capture) = &mut self.capture
            && !self.stale
        {
            capture.update(gpu)?;
        }
        Ok(self.capture.as_ref().and_then(GraphicsCapture::picture))
    }

    fn status(&self) -> InputStatus {
        match self.shared.shown.lock().status.clone() {
            InputStatus::Live if self.capture.is_none() => InputStatus::Starting,
            status => status,
        }
    }

    fn update(&mut self, kind: &SourceKind) -> bool {
        let SourceKind::Browser(new) = kind else {
            return false;
        };
        // Another address needs a new web view, because a page that hangs would block it.
        if self.shared.wanted.lock().settings.url.trim() != new.url.trim() {
            return false;
        }
        self.shared.change(|w| w.settings = new.clone());
        true
    }

    fn hide(&mut self) {
        if self.visible {
            (self.visible, self.stale, self.next) = (false, true, None);
            self.shared.change(|w| w.visible = false);
        }
    }
}

impl Drop for BrowserInput {
    fn drop(&mut self) {
        // The thread closes the page. Nobody waits for that.
        self.shared.change(|w| w.closed = true);
    }
}
