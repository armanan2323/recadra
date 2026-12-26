//! Actions that start with a key press.

use recadra_core::{Result, SourceId};
use recadra_engine::RecorderPhase;
use recadra_hotkeys::{HotkeyProblem, KeyCombo, find_problems};
use recadra_project::{HotkeyAction, HotkeyBinding, HotkeyScope};

use crate::edit::Edit;
use crate::event::Change;
use crate::studio::{State, Studio};

fn combo(binding: &HotkeyBinding) -> Option<KeyCombo> {
    binding.keys.parse().ok()
}

impl Studio {
    /// Registers the hotkeys that work in every program.
    pub(crate) fn apply_hotkeys(&self, state: &mut State) {
        let guard = self.hotkeys.lock();
        let Some(hotkeys) = &*guard else { return };
        let bindings = &state.settings.hotkeys;
        let mut problems = find_problems(bindings);
        let global: Vec<(u32, KeyCombo)> = (0..)
            .zip(bindings)
            .filter(|(n, b)| {
                b.scope == HotkeyScope::Global && !problems.iter().any(|p| p.index == *n)
            })
            .filter_map(|(n, b)| Some((n, combo(b)?)))
            .collect();
        if state.hotkeys_suspended {
            hotkeys.set(Vec::new());
            return;
        }
        let results = hotkeys.set(global.iter().map(|(_, combo)| *combo).collect());
        for ((index, _), result) in global.iter().zip(results) {
            if let Err(e) = result {
                problems.push(HotkeyProblem {
                    index: *index,
                    message: e.message,
                    conflict: None,
                });
            }
        }
        if state.hotkey_problems != problems {
            state.hotkey_problems = problems;
            self.events
                .send(Change::Hotkeys(state.hotkey_problems.clone()));
        }
    }

    /// Switches all hotkeys off while the user chooses a new combination.
    pub fn suspend_hotkeys(&self, suspended: bool) -> Result<()> {
        let mut state = self.state.lock();
        if state.hotkeys_suspended != suspended {
            state.hotkeys_suspended = suspended;
            self.apply_hotkeys(&mut state);
        }
        Ok(())
    }

    /// Checks hotkeys before they are saved.
    pub fn check_hotkeys(&self, hotkeys: Vec<HotkeyBinding>) -> Result<Vec<HotkeyProblem>> {
        Ok(find_problems(&hotkeys))
    }

    pub(crate) fn pressed(&self, pressed: &KeyCombo) {
        let action = {
            let state = self.state.lock();
            let mut bindings = state.settings.hotkeys.iter();
            bindings
                .find(|b| b.scope == HotkeyScope::Global && combo(b).as_ref() == Some(pressed))
                .map(|b| b.action.clone())
        };
        if let Some(action) = action {
            tracing::debug!(?action, "hotkey");
            let _ = self.perform(action);
        }
    }

    fn set_muted(&self, source: &SourceId, muted: Option<bool>) -> Result<()> {
        // Hotkeys can belong to sources of another collection.
        let known = self.state.lock().collection.source(source).map(|s| s.audio);
        let Ok(mut audio) = known else { return Ok(()) };
        audio.muted = muted.unwrap_or(!audio.muted);
        self.edit(Edit::SetAudio {
            source: source.clone(),
            audio,
        })
        .map(|_| ())
    }

    /// Moves through the list of scenes and starts again at its end.
    fn step_scene(&self, step: isize) -> Result<()> {
        let mut state = self.state.lock();
        let scenes = &state.collection.scenes;
        let current = scenes
            .iter()
            .position(|s| s.id == state.collection.current_scene);
        let next = current.unwrap_or(0) as isize + step;
        let id = scenes[next.rem_euclid(scenes.len() as isize) as usize]
            .id
            .clone();
        self.switch_scene_locked(&mut state, &id)
    }

    /// Runs what can take a moment on a thread of its own.
    fn detached(&self, work: impl FnOnce(&Studio) -> Result<()> + Send + 'static) -> Result<()> {
        let me = self.me.clone();
        std::thread::Builder::new()
            .name("hotkey".into())
            .spawn(move || {
                if let Some(studio) = me.upgrade()
                    && let Err(e) = work(&studio)
                {
                    studio.events.error(&e);
                }
            })?;
        Ok(())
    }

    /// Does what a hotkey stands for.
    pub fn perform(&self, action: HotkeyAction) -> Result<()> {
        use HotkeyAction as A;
        let result = match action {
            A::StartRecording if !self.recorder.is_idle() => Ok(()),
            A::StopRecording if self.recorder.is_idle() => Ok(()),
            A::StartStreaming if !self.streamer.is_idle() => Ok(()),
            A::StopStreaming if self.streamer.is_idle() => Ok(()),
            A::ToggleRecording if !self.recorder.is_idle() => self.recorder.stop(),
            A::ToggleStreaming if !self.streamer.is_idle() => self.streamer.stop(),
            A::StartRecording | A::ToggleRecording => self.detached(Self::start_recording),
            A::StartStreaming | A::ToggleStreaming => self.detached(Self::start_streaming),
            A::StopRecording => self.recorder.stop(),
            A::StopStreaming => self.streamer.stop(),
            A::TogglePause => match self.recorder.status().phase {
                RecorderPhase::Recording => self.recorder.set_paused(true),
                RecorderPhase::Paused => self.recorder.set_paused(false),
                _ => Ok(()),
            },
            A::Mute { source } => self.set_muted(&source, Some(true)),
            A::Unmute { source } => self.set_muted(&source, Some(false)),
            A::ToggleMute { source } => self.set_muted(&source, None),
            A::SwitchScene { scene } => {
                let known = self.state.lock().collection.scene(&scene).is_ok();
                if known {
                    self.switch_scene(scene)
                } else {
                    Ok(())
                }
            }
            A::NextScene => self.step_scene(1),
            A::PreviousScene => self.step_scene(-1),
            A::Screenshot => self.detached(Self::take_screenshot),
            A::ToggleReplay if self.replay.is_off() => self.detached(Self::start_replay),
            A::ToggleReplay => self.replay.stop(),
            A::SaveReplay => self.detached(Self::save_replay),
        };
        if let Err(e) = &result {
            self.events.error(e);
        }
        // The user has already been told.
        Ok(())
    }
}
