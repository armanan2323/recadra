//! Runs one output at a time from opening it until everything was written.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rift_core::{Error, Result};
use rift_encoding::{Outcome, SessionStatus};

use crate::engine::Output;

/// An output together with what its owner needs to know about it.
pub struct Running<T> {
    pub output: Output,
    pub data: Arc<T>,
    finishing: AtomicBool,
}

impl<T> Running<T> {
    /// The end was requested, but not everything is written yet.
    pub fn is_finishing(&self) -> bool {
        self.finishing.load(Ordering::Acquire)
    }
}

pub enum Slot<T> {
    Idle,
    /// Encoders and the destination are being opened.
    Starting,
    Active(Arc<Running<T>>),
}

pub struct Runner<T> {
    /// For messages, such as "recording".
    name: &'static str,
    slot: Mutex<Slot<T>>,
}

impl<T: Send + Sync + 'static> Runner<T> {
    pub fn new(name: &'static str) -> Arc<Self> {
        Arc::new(Self {
            name,
            slot: Mutex::new(Slot::Idle),
        })
    }

    /// Opens an output with `open`. `started` runs before anything else can happen to it.
    /// `ended` runs once on another thread, when the next output can already be started.
    pub fn start(
        self: &Arc<Self>,
        open: impl FnOnce() -> Result<(Output, T)>,
        started: impl FnOnce(&Running<T>),
        ended: impl FnOnce(&T, &SessionStatus, Outcome) + Send + 'static,
    ) -> Result<Arc<Running<T>>> {
        {
            let mut slot = self.slot.lock();
            if !matches!(*slot, Slot::Idle) {
                return Err(Error::state(format!("A {} is already running.", self.name)));
            }
            *slot = Slot::Starting;
        }
        let opened = open().and_then(|(output, data)| {
            let running = Arc::new(Running {
                output,
                data: Arc::new(data),
                finishing: AtomicBool::new(false),
            });
            let (runner, watched) = (self.clone(), running.clone());
            std::thread::Builder::new()
                .name(format!("{} watcher", self.name))
                .spawn(move || runner.watch(watched, ended))?;
            started(&running);
            Ok(running)
        });
        *self.slot.lock() = match &opened {
            Ok(running) => Slot::Active(running.clone()),
            Err(_) => Slot::Idle,
        };
        opened
    }

    fn watch(&self, running: Arc<Running<T>>, ended: impl FnOnce(&T, &SessionStatus, Outcome)) {
        let outcome = loop {
            if let Some(outcome) = running.output.wait(Duration::from_secs(1)) {
                break outcome;
            }
        };
        // `start` stores the output and reports it first.
        while matches!(*self.slot.lock(), Slot::Starting) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let status = running.output.status();
        let data = running.data.clone();
        drop(running);
        // The value is dropped after the lock was released.
        let last = std::mem::replace(&mut *self.slot.lock(), Slot::Idle);
        drop(last);
        ended(&data, &status, outcome);
    }

    /// Looks at the current output while nothing can change it.
    pub fn with<R>(&self, look: impl FnOnce(&Slot<T>) -> R) -> R {
        look(&self.slot.lock())
    }

    pub fn is_idle(&self) -> bool {
        self.with(|slot| matches!(slot, Slot::Idle))
    }

    pub fn active(&self) -> Result<Arc<Running<T>>> {
        self.with(|slot| match slot {
            Slot::Active(running) => Ok(running.clone()),
            Slot::Starting => Err(Error::state(format!(
                "The {} is still starting.",
                self.name
            ))),
            Slot::Idle => Err(Error::state(format!("There is no running {}.", self.name))),
        })
    }

    /// Ends the output. Repeated calls are harmless.
    pub fn stop(&self) -> Result<()> {
        let running = self.active()?;
        if !running.finishing.swap(true, Ordering::AcqRel) {
            running.output.stop();
        }
        Ok(())
    }

    /// Ends a running output and waits until everything was written. Returns false when
    /// that takes longer than `timeout`.
    pub fn finish(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        while !self.is_idle() {
            // Fails while the output is still starting.
            let _ = self.stop();
            if start.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }
}
