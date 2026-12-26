//! Hotkeys that Windows reports while any program is in front.

use std::collections::HashMap;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use recadra_core::{Error, ErrorKind, Result};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_USER,
};

use crate::combo::KeyCombo;

/// Wakes the thread after a command was sent.
const WAKE: u32 = WM_APP + 1;

enum Command {
    Set(Vec<KeyCombo>, Sender<Vec<Result<()>>>),
    Quit,
}

/// Registers hotkeys on a thread of its own, because Windows delivers them there. All of
/// them are released when this value is dropped.
pub struct GlobalHotkeys {
    thread_id: u32,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

fn modifiers(combo: &KeyCombo) -> HOT_KEY_MODIFIERS {
    let mut flags = MOD_NOREPEAT;
    for (active, flag) in [
        (combo.ctrl, MOD_CONTROL),
        (combo.alt, MOD_ALT),
        (combo.shift, MOD_SHIFT),
    ] {
        if active {
            flags |= flag;
        }
    }
    flags
}

#[derive(Default)]
struct Registered {
    ids: HashMap<KeyCombo, i32>,
    next: i32,
}

impl Registered {
    fn set(&mut self, combos: &[KeyCombo]) -> Vec<Result<()>> {
        self.ids.retain(|combo, id| {
            let keep = combos.contains(combo);
            if !keep {
                // SAFETY: the id was registered on this thread.
                let _ = unsafe { UnregisterHotKey(None, *id) };
            }
            keep
        });
        combos.iter().map(|combo| self.add(combo)).collect()
    }

    fn add(&mut self, combo: &KeyCombo) -> Result<()> {
        if self.ids.contains_key(combo) {
            return Ok(());
        }
        // Programs may use ids up to 0xBFFF.
        self.next = self.next % 0xBFFF + 1;
        let id = self.next;
        // SAFETY: without a window the hotkey belongs to this thread, which removes it.
        unsafe { RegisterHotKey(None, id, modifiers(combo), combo.key as u32) }.map_err(|e| {
            if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
                Error::new(
                    ErrorKind::AlreadyExists,
                    format!("{combo} is already used by another program."),
                )
            } else {
                Error::from(e)
            }
        })?;
        self.ids.insert(*combo, id);
        Ok(())
    }

    fn pressed(&self, id: i32) -> Option<KeyCombo> {
        self.ids
            .iter()
            .find(|(_, n)| **n == id)
            .map(|(combo, _)| *combo)
    }
}

fn run(commands: &Receiver<Command>, on_press: &dyn Fn(KeyCombo)) {
    let mut registered = Registered::default();
    let mut message = MSG::default();
    // SAFETY: `message` is writable. Zero and -1 end the loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_HOTKEY => {
                if let Some(combo) = registered.pressed(message.wParam.0 as i32) {
                    on_press(combo);
                }
            }
            WAKE => {
                for command in commands.try_iter() {
                    match command {
                        Command::Set(combos, reply) => {
                            let _ = reply.send(registered.set(&combos));
                        }
                        Command::Quit => {
                            registered.set(&[]);
                            return;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    registered.set(&[]);
}

impl GlobalHotkeys {
    /// `on_press` runs on the thread of the hotkeys and must not block.
    pub fn start(on_press: impl Fn(KeyCombo) + Send + 'static) -> Result<Self> {
        let (commands, queue) = unbounded();
        let (ready, started) = bounded(1);
        let thread = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                let mut message = MSG::default();
                // SAFETY: creates the message queue, which must exist before the first command.
                unsafe {
                    let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
                    let _ = ready.send(GetCurrentThreadId());
                }
                run(&queue, &on_press);
            })?;
        let thread_id = started
            .recv()
            .map_err(|_| Error::internal("The hotkey thread did not start."))?;
        Ok(Self {
            thread_id,
            commands,
            thread: Some(thread),
        })
    }

    fn send(&self, command: Command) -> Result<()> {
        let ended = || Error::internal("The hotkey thread has ended.");
        self.commands.send(command).map_err(|_| ended())?;
        // SAFETY: the thread has a message queue. The message carries no pointers.
        unsafe { PostThreadMessageW(self.thread_id, WAKE, WPARAM(0), LPARAM(0)) }
            .map_err(|_| ended())
    }

    /// Replaces all registered combinations. The results have the same order. Combinations
    /// that fail are usually taken by other programs.
    pub fn set(&self, combos: Vec<KeyCombo>) -> Vec<Result<()>> {
        let count = combos.len();
        let (reply, results) = bounded(1);
        let failed = |e: Error| {
            std::iter::repeat_with(|| Err(e.clone()))
                .take(count)
                .collect()
        };
        if let Err(e) = self.send(Command::Set(combos, reply)) {
            return failed(e);
        }
        results
            .recv()
            .unwrap_or_else(|_| failed(Error::internal("The hotkey thread has ended.")))
    }
}

impl Drop for GlobalHotkeys {
    fn drop(&mut self) {
        if self.send(Command::Quit).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn combo(keys: &str) -> KeyCombo {
        keys.parse().unwrap()
    }

    #[test]
    fn combinations_are_registered_reported_and_released() {
        let (tx, rx) = unbounded();
        let hotkeys = GlobalHotkeys::start(move |c| tx.send(c).unwrap()).unwrap();
        // Combinations that no program uses.
        let (a, b) = (combo("Ctrl+Alt+Shift+F22"), combo("Ctrl+Alt+Shift+F21"));
        assert!(hotkeys.set(vec![a, b]).iter().all(Result::is_ok));

        // Another owner cannot register the same keys.
        let other = GlobalHotkeys::start(|_| {}).unwrap();
        let results = other.set(vec![a]);
        let error = results[0].as_ref().unwrap_err();
        assert_eq!(error.kind, ErrorKind::AlreadyExists);
        assert!(error.message.contains("another program"));

        // What Windows sends when the keys are pressed. Real key presses would go to the
        // program that is in front.
        for id in [2, 99, 1] {
            // SAFETY: the message carries no pointers.
            unsafe { PostThreadMessageW(hotkeys.thread_id, WM_HOTKEY, WPARAM(id), LPARAM(0)) }
                .unwrap();
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), b);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), a);

        // Unchanged combinations stay registered, others become free.
        assert!(hotkeys.set(vec![b]).iter().all(Result::is_ok));
        assert!(other.set(vec![a])[0].is_ok());
        assert!(other.set(vec![a, b])[1].is_err());
        drop(hotkeys);
        assert!(other.set(vec![a, b]).iter().all(Result::is_ok));
    }
}
