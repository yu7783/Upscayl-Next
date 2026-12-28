//! The job queue: one job after the other, on its own kind of job, so that the
//! Stop button leaves it alone. It lives in memory and is lost on quit.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::channels;
use crate::dispatch::{answer, parse, Handler};
use crate::images::{self, Report, Run};
use crate::jobs::{lock, JobContext, JobKind};
use crate::types::{
    BatchUpscaylPayload, ImageUpscaylPayload, ItemStatus, MultiModelUpscaylPayload,
    QueueAddPayload, QueueJob, QueueJobStatus, QueueJobType, QueueReorderPayload, QueueSnapshot,
    VideoUpscaylPayload,
};
use crate::{App, Error};

/// A long batch must not collect thousands of warnings.
const MAX_WARNINGS: usize = 20;

#[derive(Default)]
struct State {
    jobs: Vec<QueueJob>,
    running: bool,
    paused: bool,
}

impl State {
    fn snapshot(&self) -> QueueSnapshot {
        QueueSnapshot {
            jobs: self.jobs.clone(),
            is_running: self.running,
            is_paused: self.paused,
        }
    }

    fn job(&mut self, id: &str) -> Option<&mut QueueJob> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }

    /// Swap a waiting job with its waiting neighbour.
    fn reorder(&mut self, id: &str, up: bool) {
        let Some(from) = self.jobs.iter().position(|job| job.id == id) else {
            return;
        };
        let to = if up {
            from.checked_sub(1)
        } else {
            Some(from + 1)
        };
        let waiting = |index: usize| {
            self.jobs
                .get(index)
                .is_some_and(|job| job.status == QueueJobStatus::Pending)
        };
        if let Some(to) = to.filter(|&to| waiting(from) && waiting(to)) {
            self.jobs.swap(from, to);
        }
    }
}

#[derive(Default)]
struct Queue(Mutex<State>);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

/// "job-<ms>-<5 characters>", as version 2 wrote them.
fn new_id() -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut suffix = String::new();
    for _ in 0..5 {
        suffix.insert(0, char::from_digit((number % 36) as u32, 36).unwrap_or('0'));
        number /= 36;
    }
    format!("job-{}-{suffix}", now_ms())
}

/// Change the queue and tell the page.
fn update<T>(app: &App, change: impl FnOnce(&mut State) -> T) -> T {
    let queue = app.state::<Queue>();
    let mut state = lock(&queue.0);
    let result = change(&mut state);
    // Sent under the lock, so that the page gets the states in their order.
    app.emit(channels::QUEUE_UPDATE, state.snapshot());
    result
}

fn snapshot(app: &App) -> Result<Value, String> {
    let queue = app.state::<Queue>();
    let state = lock(&queue.0).snapshot();
    answer(state)
}

/// What a running job reports to its entry.
struct Entry<'a> {
    app: &'a App,
    id: &'a str,
    shown: Option<u32>,
}

impl Entry<'_> {
    fn progress(&mut self, percent: f64) {
        let percent = percent.clamp(0.0, 100.0).round() as u32;
        if self.shown.replace(percent) != Some(percent) {
            update(self.app, |state| {
                if let Some(job) = state.job(self.id) {
                    job.progress = percent;
                }
            });
        }
    }

    fn warn(&mut self, warning: String) {
        update(self.app, |state| {
            if let Some(job) = state.job(self.id) {
                if job.warnings.len() < MAX_WARNINGS && !job.warnings.contains(&warning) {
                    job.warnings.push(warning);
                }
            }
        });
    }
}

/// Run the work of one entry and return where its result is.
fn execute(
    app: &Arc<App>,
    job: &Arc<JobContext>,
    entry: &mut Entry,
    kind: QueueJobType,
    payload: Value,
) -> crate::Result<String> {
    if kind == QueueJobType::Video {
        let payload: VideoUpscaylPayload = parse(payload).map_err(Error::Failed)?;
        let entry = std::cell::RefCell::new(entry);
        let done = crate::video::upscale_video(
            app,
            job,
            &payload,
            &mut |info| entry.borrow_mut().progress(info.percent),
            &mut |warning| entry.borrow_mut().warn(warning.to_string()),
        )?;
        job.check()?;
        return done
            .map(|info| info.output_path)
            .ok_or_else(|| Error::failed("Video upscale did not produce output."));
    }
    // The pass of a double upscale: (done before it, number of passes).
    let mut pass = (0.0, 1.0);
    let mut report = |report: Report| match report {
        Report::Pass { pass: now, total } => pass = (f64::from(now) - 1.0, f64::from(total)),
        Report::Progress(part) => entry.progress((pass.0 + f64::from(part)) / pass.1 * 100.0),
        Report::Folder(info) => entry.progress(info.fraction * 100.0),
        Report::Model(info) => entry.progress(f64::from(info.overall_percent)),
        Report::Warning(text) => entry.warn(text),
        Report::MetadataError(text) => entry.warn(format!("Could not copy metadata: {text}")),
        Report::Resizing
        | Report::Successful
        | Report::Result(_)
        | Report::Skipped(_)
        | Report::Saved(_) => {}
    };
    let mut run = Run::new(app, job, &mut report);
    let output = match kind {
        QueueJobType::Image | QueueJobType::Double => {
            let payload: ImageUpscaylPayload = parse(payload).map_err(Error::Failed)?;
            let done = if kind == QueueJobType::Double {
                images::run_double(&mut run, &payload)?
            } else {
                images::run_image(&mut run, &payload)?
            };
            done.output
        }
        QueueJobType::Batch => {
            let payload: BatchUpscaylPayload = parse(payload).map_err(Error::Failed)?;
            images::run_batch(&mut run, &payload)?
        }
        QueueJobType::MultiModel => {
            let payload: MultiModelUpscaylPayload = parse(payload).map_err(Error::Failed)?;
            let results = images::run_compare(&mut run, &payload)?;
            job.check()?;
            // In the queue one failing model fails the job.
            if let Some(failed) = results.iter().find(|r| r.status == ItemStatus::Error) {
                let error = failed.error.clone().unwrap_or_default();
                return Err(Error::Failed(format!("{}: {error}", failed.model_id)));
            }
            crate::output::resolve_path(std::path::Path::new(&payload.image.output_path))
        }
        QueueJobType::Video => return Err(Error::failed("Unknown job")),
    };
    Ok(output.to_string_lossy().into_owned())
}

/// The next waiting job, marked as running, and its job context.
fn take_next(app: &App) -> Option<(QueueJob, Arc<JobContext>)> {
    update(app, |state| {
        let next = state
            .jobs
            .iter_mut()
            .find(|job| job.status == QueueJobStatus::Pending)
            // Nothing starts while the app quits.
            .filter(|_| !state.paused && !app.quitting.load(Ordering::SeqCst));
        let Some(job) = next else {
            state.running = false;
            return None;
        };
        job.status = QueueJobStatus::Running;
        job.started_at = Some(now_ms());
        job.progress = 0;
        // Under the lock of the queue: a cancel finds either both or neither.
        Some((job.clone(), app.jobs.start(JobKind::Queue)))
    })
}

fn process(app: &Arc<App>) {
    let mut completed = 0;
    while let Some((next, job)) = take_next(app) {
        app.log(&format!(
            "📋 Queue starting [{:?}]: {}",
            next.kind, next.label
        ));
        let mut entry = Entry {
            app,
            id: &next.id,
            shown: None,
        };
        // A panic must not leave the queue running for ever.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute(app, &job, &mut entry, next.kind, next.payload.clone())
                .and_then(|output| job.check().map(|()| output))
        }))
        .unwrap_or_else(|_| Err(Error::failed("Something went wrong.")));
        let stopped = job.stopped();
        app.jobs.finish(&job);
        update(app, |state| {
            let Some(entry) = state.job(&next.id) else {
                return;
            };
            entry.finished_at = Some(now_ms());
            match result {
                Ok(output) => {
                    entry.status = QueueJobStatus::Done;
                    entry.progress = 100;
                    entry.output_path = Some(output);
                    completed += 1;
                    app.log(&format!("✅ Queue finished: {}", next.label));
                }
                Err(_) if stopped => {
                    entry.status = QueueJobStatus::Cancelled;
                    entry.error = Some("Cancelled by user".into());
                }
                Err(error) => {
                    app.log(&format!("❌ Queue job failed ({}): {error}", next.label));
                    entry.status = QueueJobStatus::Error;
                    entry.error = Some(error.to_string());
                }
            }
        });
    }
    let paused = lock(&app.state::<Queue>().0).paused;
    if completed > 0 && !paused {
        app.notify(
            "Upscayl-Next Queue",
            &format!("Finished {completed} queued job(s)!"),
        );
    }
}

/// Start working through the queue, unless that is happening.
fn start(app: &Arc<App>) {
    let idle = update(app, |state| {
        state.paused = false;
        !std::mem::replace(&mut state.running, true)
    });
    if !idle {
        return;
    }
    let other = app.clone();
    let spawned = std::thread::Builder::new()
        .name("queue".into())
        .spawn(move || process(&other));
    if let Err(error) = spawned {
        app.log(&format!("Could not start the queue: {error}"));
        update(app, |state| state.running = false);
    }
}

fn get(app: &Arc<App>, _: Value) -> Result<Value, String> {
    snapshot(app)
}

fn add(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let input: QueueAddPayload = parse(payload)?;
    let may_start = update(app, |state| {
        state.jobs.push(QueueJob {
            id: new_id(),
            kind: input.kind,
            label: input.label,
            detail: input.detail,
            created_at: now_ms(),
            payload: input.payload,
            ..Default::default()
        });
        !state.running && !state.paused
    });
    if input.auto_start && may_start {
        start(app);
    }
    snapshot(app)
}

fn remove(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let id = payload.as_str().unwrap_or_default();
    update(app, |state| {
        state
            .jobs
            .retain(|job| job.id != id || job.status == QueueJobStatus::Running)
    });
    snapshot(app)
}

fn reorder(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let request: QueueReorderPayload = parse(payload)?;
    update(app, |state| {
        state.reorder(&request.job_id, request.direction == "up")
    });
    snapshot(app)
}

fn clear(app: &Arc<App>, _: Value) -> Result<Value, String> {
    update(app, |state| {
        state.jobs.retain(|job| {
            matches!(
                job.status,
                QueueJobStatus::Pending | QueueJobStatus::Running
            )
        })
    });
    snapshot(app)
}

fn resume(app: &Arc<App>, _: Value) -> Result<Value, String> {
    start(app);
    snapshot(app)
}

fn pause(app: &Arc<App>, _: Value) -> Result<Value, String> {
    update(app, |state| state.paused = true);
    snapshot(app)
}

/// Cancel the running job and leave the waiting ones paused.
fn cancel(app: &Arc<App>, _: Value) -> Result<Value, String> {
    update(app, |state| {
        state.paused |= state.running;
        app.jobs.stop(JobKind::Queue);
    });
    snapshot(app)
}

pub(super) fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::QUEUE_GET, Handler::Invoke(get)),
        (channels::QUEUE_ADD, Handler::Invoke(add)),
        (channels::QUEUE_REMOVE, Handler::Invoke(remove)),
        (channels::QUEUE_REORDER, Handler::Invoke(reorder)),
        (channels::QUEUE_CLEAR, Handler::Invoke(clear)),
        (channels::QUEUE_START, Handler::Invoke(resume)),
        (channels::QUEUE_PAUSE, Handler::Invoke(pause)),
        (channels::QUEUE_CANCEL, Handler::Invoke(cancel)),
    ]
}
