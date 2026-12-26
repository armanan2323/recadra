//! Capture of games.
//!
//! Finds the program that fills a monitor and captures its window through Windows
//! Graphics Capture. Nothing is injected into the game, so this works with
//! anti-cheat software. Games in exclusive fullscreen mode that bypass the desktop
//! have to be captured as a display.

use recadra_core::{Result, Timestamp, now};
use recadra_devices::window::{fullscreen_window, refresh_window};
use recadra_scenes::source::GameSettings;
use recadra_scenes::{GameCaptureMode, WindowMatch};
use recadra_video::{Gpu, Picture, Renderer};

use crate::{InputStatus, VideoInput, WindowInput};

/// Time between two attempts to find a game.
const SEARCH_INTERVAL_NS: i64 = 500_000_000;

pub struct GameInput {
    settings: GameSettings,
    current: Option<(isize, WindowInput)>,
    next_search: Timestamp,
    problem: Option<String>,
}

impl GameInput {
    pub fn new(settings: &GameSettings) -> Self {
        Self {
            settings: settings.clone(),
            current: None,
            next_search: Timestamp(0),
            problem: None,
        }
    }

    fn find(&self) -> Option<isize> {
        match self.settings.mode {
            GameCaptureMode::AnyFullscreen => fullscreen_window().map(|w| w.handle),
            GameCaptureMode::SpecificWindow => {
                let target = self.settings.target.as_ref()?;
                recadra_devices::find_window(target, WindowMatch::Program)
                    .ok()
                    .map(|w| w.handle)
            }
        }
    }

    fn search(&mut self, gpu: &Gpu) {
        // The current game stays selected while its window exists, also when the user
        // switches to another program.
        if let Some((handle, _)) = &self.current
            && refresh_window(*handle).is_none()
        {
            self.current = None;
        }
        let Some(handle) = self.find() else { return };
        if self.current.as_ref().is_some_and(|(h, _)| *h == handle) {
            return;
        }
        match WindowInput::for_handle(gpu, handle, self.settings.capture_cursor, false) {
            Ok(input) => {
                self.current = Some((handle, input));
                self.problem = None;
            }
            Err(e) => {
                tracing::warn!(error = %e.log_line(), "game window cannot be captured");
                self.problem = Some(
                    "The game does not allow window capture. Use a display source instead.".into(),
                );
            }
        }
    }
}

impl VideoInput for GameInput {
    fn poll(&mut self, gpu: &Gpu, renderer: &Renderer) -> Result<Option<Picture>> {
        let time = now();
        if time >= self.next_search {
            self.next_search = time.offset_ns(SEARCH_INTERVAL_NS);
            self.search(gpu);
        }
        let Some((_, input)) = &mut self.current else {
            return Ok(None);
        };
        match input.poll(gpu, renderer) {
            Ok(picture) => Ok(picture),
            // The game ended. The search for the next one continues.
            Err(_) => {
                self.current = None;
                Ok(None)
            }
        }
    }

    fn status(&self) -> InputStatus {
        if let Some((_, input)) = &self.current {
            return input.status();
        }
        let reason = self
            .problem
            .clone()
            .unwrap_or_else(|| match self.settings.mode {
                GameCaptureMode::AnyFullscreen => {
                    "Waiting for a program that fills the screen.".into()
                }
                GameCaptureMode::SpecificWindow if self.settings.target.is_none() => {
                    "Choose a game window.".into()
                }
                GameCaptureMode::SpecificWindow => "Waiting for the game to start.".into(),
            });
        InputStatus::Waiting { reason }
    }
}
