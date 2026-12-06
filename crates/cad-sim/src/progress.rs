//! Progress and cancellation of a long study (generative design), shared
//! with the thread that shows it: the study moves the counters, the viewer
//! reads them and may ask it to stop. Neither changes what the study
//! computes; a cancelled study ends with [`crate::SimError::Cancelled`] at
//! its next check (once per optimisation iteration).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

/// What a study is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Not started.
    Waiting,
    /// Filling the design space with elements, finding the supports and
    /// loads.
    Setup,
    /// Optimising (see [`Progress::iterations`]).
    Optimizing,
    /// Checking the result with a static solve.
    Checking,
    /// Making the outcome's surface.
    Surfacing,
    /// Finished (or failed, or cancelled).
    Done,
}

impl Stage {
    fn from_u8(v: u8) -> Stage {
        match v {
            1 => Stage::Setup,
            2 => Stage::Optimizing,
            3 => Stage::Checking,
            4 => Stage::Surfacing,
            5 => Stage::Done,
            _ => Stage::Waiting,
        }
    }

    /// The stage as the progress bar says it.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Waiting => "Waiting",
            Stage::Setup => "Setting up the design space",
            Stage::Optimizing => "Optimizing",
            Stage::Checking => "Checking the outcome",
            Stage::Surfacing => "Making the surface",
            Stage::Done => "Done",
        }
    }
}

/// The counters of a running study.
#[derive(Debug, Default)]
pub struct Progress {
    stage: AtomicU8,
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
}

impl Progress {
    /// Asks the study to stop at its next check.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Was the study asked to stop?
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// What it is doing.
    pub fn stage(&self) -> Stage {
        Stage::from_u8(self.stage.load(Ordering::Relaxed))
    }

    /// Optimisation iterations done and planned.
    pub fn iterations(&self) -> (usize, usize) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// The share of the work done, 0 to 1 (the iterations are most of it).
    pub fn fraction(&self) -> f64 {
        let (done, total) = self.iterations();
        let iter = if total == 0 {
            0.0
        } else {
            done as f64 / total as f64
        };
        match self.stage() {
            Stage::Waiting => 0.0,
            Stage::Setup => 0.02,
            Stage::Optimizing => 0.05 + 0.85 * iter,
            Stage::Checking => 0.9,
            Stage::Surfacing => 0.96,
            Stage::Done => 1.0,
        }
    }

    pub(crate) fn set_stage(&self, s: Stage) {
        self.stage.store(s as u8, Ordering::Relaxed);
    }

    pub(crate) fn start_iterations(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        self.set_stage(Stage::Optimizing);
    }

    pub(crate) fn iteration_done(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    /// `Err(Cancelled)` once the study was asked to stop.
    pub(crate) fn check(&self) -> crate::SimResult<()> {
        if self.cancelled() {
            Err(crate::SimError::Cancelled)
        } else {
            Ok(())
        }
    }
}
