//! Runs one output at a time from opening it until everything was written.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use recadra_core::{Error, Result};
use recadra_encoding::{Outcome, SessionStatus};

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
    /// Outputs that have ended while `ended` still runs for them.
    reporting: AtomicUsize,
}

/// Counts one of them until it is dropped, also if `ended` panics.
struct Reporting<'a>(&'a AtomicUsize);

impl<'a> Reporting<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}

impl Drop for Reporting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl<T: Send + Sync + 'static> Runner<T> {
    pub fn new(name: &'static str) -> Arc<Self> {
        Arc::new(Self {
            name,
            slot: Mutex::new(Slot::Idle),
            reporting: AtomicUsize::new(0),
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
        // Starts before the slot is free, so that `finish` cannot miss it.
        let _reporting = Reporting::new(&self.reporting);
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

    /// Ends a running output and waits until everything was written and `ended` has returned.
    /// Returns false when that takes longer than `timeout`.
    pub fn finish(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        while !self.is_idle() || self.reporting.load(Ordering::Acquire) > 0 {
            // Fails while the output is still starting, and when only the report is missing.
            let _ = self.stop();
            if start.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }
}
