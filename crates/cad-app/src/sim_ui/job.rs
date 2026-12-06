//! Generate on another thread: the study's setup is built from the
//! document as `generate.design` would build it
//! (`Document::generative_setup`), designed by `cad_sim::generate_with`
//! while the frames go on (a progress bar, Cancel), and handed back to the
//! document (`Document::remember_generative`) before the command runs, so
//! the command's regeneration finds the outcome instead of designing it
//! again. The command stays the one way the study enters the timeline: one
//! undo step, as an agent gets it.

use super::SimDialog;
use crate::app::CadApp;
use cad_doc::{BodyId, FeatureId};
use cad_sim::{GenerativeSetup, Outcome, Progress};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

/// What the thread sends back.
type Designed = Result<(GenerativeSetup, Outcome), cad_sim::SimError>;

/// A study being designed.
pub struct Job {
    rx: Receiver<Designed>,
    /// Its progress (and its cancel flag).
    pub progress: Arc<Progress>,
    /// The command arguments it was started with.
    args: Value,
    /// The study it edits (`None`: a new one).
    edit: Option<FeatureId>,
    /// When it started.
    pub started: Instant,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("stage", &self.progress.stage())
            .field("iterations", &self.progress.iterations())
            .finish()
    }
}

impl Job {
    /// "Optimizing: iteration 12 of 25 · 8 s".
    pub fn status(&self) -> String {
        let p = &self.progress;
        let secs = self.started.elapsed().as_secs();
        let stage = p.stage();
        match stage {
            cad_sim::Stage::Optimizing => {
                let (done, total) = p.iterations();
                format!("Optimizing: iteration {} of {total} · {secs} s", done + 1)
            }
            _ => format!("{} · {secs} s", stage.label()),
        }
    }
}

/// The study `args` describe, as `generate.design` (or `feature.edit` of
/// `edit`) would add it, and its setup; or why it cannot run.
fn study(app: &CadApp, args: &Value, edit: Option<FeatureId>) -> Result<GenerativeSetup, String> {
    let g = cad_api::generative_feature(&app.session, args).map_err(|e| e.to_string())?;
    app.session.document.generative_setup(&g, edit)
}

/// Starts designing the study the window describes. Returns the error to
/// show when it cannot start.
pub fn start(app: &mut CadApp, d: &mut SimDialog) -> Result<(), String> {
    if d.job.is_some() {
        return Err("a study is already being designed".into());
    }
    let args = super::args(d);
    let setup = study(app, &args, d.editing)?;
    let progress = Arc::new(Progress::default());
    let (tx, rx) = channel();
    let p = progress.clone();
    std::thread::Builder::new()
        .name("generative design".into())
        .spawn(move || {
            let r = cad_sim::generate_with(&setup, &p).map(|o| (setup, o));
            let _ = tx.send(r);
        })
        .map_err(|e| format!("cannot start the study: {e}"))?;
    d.job = Some(Job {
        rx,
        progress,
        args,
        edit: d.editing,
        started: Instant::now(),
    });
    d.active = None;
    d.report.clear();
    app.status = "Generative Design: generating…".into();
    Ok(())
}

/// Asks the running study to stop (it stops at its next iteration).
pub fn cancel(d: &mut SimDialog) {
    if let Some(j) = &d.job {
        j.progress.cancel();
    }
}

/// Picks up a finished study (each frame): its outcome enters the timeline
/// through the command. Returns whether a study is still running.
pub fn poll(app: &mut CadApp, d: &mut SimDialog) -> bool {
    let Some(job) = &d.job else {
        return false;
    };
    let r = match job.rx.try_recv() {
        Err(TryRecvError::Empty) => return true,
        Err(TryRecvError::Disconnected) => Err(cad_sim::SimError::Solver(
            "the study stopped unexpectedly".into(),
        )),
        Ok(r) => r,
    };
    let job = d.job.take().expect("checked");
    let secs = job.started.elapsed().as_secs_f64();
    match r {
        Err(cad_sim::SimError::Cancelled) => {
            d.report = "Cancelled: nothing was added".into();
            app.status = "Generative Design: cancelled".into();
        }
        Err(e) => {
            d.report = e.to_string();
            app.status = format!("Generative Design: {e}");
        }
        Ok((setup, outcome)) => {
            // The model may have changed while the study ran: the command
            // would then design again on this thread.
            match study(app, &job.args, job.edit) {
                Ok(now) if now == setup => {
                    app.session.document.remember_generative(setup, outcome);
                    commit(app, d, &job, secs);
                }
                Ok(_) => {
                    d.report = "The model changed while generating: Generate again".into();
                    app.status = format!("Generative Design: {}", d.report);
                }
                Err(e) => {
                    d.report = e;
                    app.status = format!("Generative Design: {}", d.report);
                }
            }
        }
    }
    false
}

/// Runs the command with the designed outcome waiting in the document.
fn commit(app: &mut CadApp, d: &mut SimDialog, job: &Job, secs: f64) {
    let r = match job.edit {
        None => app.run("generate.design", job.args.clone()),
        Some(id) => app.run(
            "feature.edit",
            json!({"id": id.0, "changes": job.args.clone()}),
        ),
    };
    match r {
        Ok(v) => {
            let outcome = match job.edit {
                None => v["feature"]["created"][0]
                    .as_str()
                    .and_then(|s| cad_api::parse_body_id(&json!(s)).ok()),
                Some(id) => Some(BodyId::new(id, 0)),
            };
            if let Some(id) = job.edit.or_else(|| outcome.map(|b| b.feature)) {
                d.editing = Some(id);
            }
            d.outcome = outcome.filter(|b| app.session.document.body(*b).is_some());
            if let Some(b) = d.outcome {
                app.session.selection.clear();
                app.session.selection.bodies = vec![b];
                app.session.revision += 1;
            }
            d.report = super::summary(&v);
            app.status = format!("Generative Design: {} ({secs:.1} s)", d.report);
        }
        Err(e) => {
            d.report = e.to_string();
            app.status = format!("Generative Design: {e}");
        }
    }
}
