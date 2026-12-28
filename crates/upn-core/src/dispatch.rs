//! Which function answers which channel. Every area lists its own channels in
//! its own file (`pub fn handlers()`), so nothing shared has to change for a new
//! one. A panic in a handler becomes an error, never a dead app.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::channels;
use crate::jobs::{JobContext, JobKind};
use crate::{App, Error};

#[derive(Clone, Copy)]
pub enum Handler {
    /// Answers with a value; may block for long.
    Invoke(fn(&Arc<App>, Value) -> Result<Value, String>),
    /// A command: `send` runs it on a thread of its own, and it reports by
    /// events.
    Send(fn(&Arc<App>, Value)),
    /// Runs inside `send` before it returns, for quick things that must happen
    /// in the order they were sent (Stop, settings).
    Now(fn(&Arc<App>, Value)),
}

pub(crate) struct Table(HashMap<&'static str, Handler>);

impl Table {
    pub(crate) fn new() -> Table {
        let areas = [
            crate::foundation::handlers(),
            crate::images::handlers(),
            crate::video::handlers(),
            crate::tools::handlers(),
            crate::content::handlers(),
            crate::estimate::handlers(),
            crate::preview::handlers(),
        ];
        let mut table = HashMap::new();
        for (channel, handler) in areas.into_iter().flatten() {
            let earlier = table.insert(channel, handler);
            debug_assert!(earlier.is_none(), "two handlers for \"{channel}\"");
        }
        Table(table)
    }

    fn get(&self, channel: &str) -> Option<Handler> {
        self.0.get(channel).copied()
    }
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| text.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "Something went wrong.".into())
}

fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|panic| panic_text(panic.as_ref()))
}

/// A command panicked outside of its `Outcome`: the page must not stay locked.
fn report_panic(app: &App, message: String) {
    app.log(&format!("❌ Command failed: {message}"));
    app.host().taskbar(None);
    app.emit(channels::UPSCAYL_ERROR, message);
}

fn run_send(app: &Arc<App>, handler: fn(&Arc<App>, Value), payload: Value) {
    if let Err(message) = guarded(|| handler(app, payload)) {
        report_panic(app, message);
    }
}

pub(crate) fn invoke(
    app: &Arc<App>,
    table: &Table,
    channel: &str,
    payload: Value,
) -> Result<Value, String> {
    match table.get(channel) {
        None => Err(format!("Unknown channel: {channel}")),
        Some(Handler::Invoke(handler)) => guarded(|| handler(app, payload))?,
        Some(Handler::Send(handler) | Handler::Now(handler)) => {
            run_send(app, handler, payload);
            Ok(Value::Null)
        }
    }
}

pub(crate) fn send(app: &Arc<App>, table: &Table, channel: &str, payload: Value) {
    let name = channel.to_string();
    let thread: Box<dyn FnOnce(Arc<App>) + Send> = match table.get(channel) {
        None => return app.log(&format!("Unknown channel: {channel}")),
        Some(Handler::Now(handler)) => return run_send(app, handler, payload),
        Some(Handler::Send(handler)) => Box::new(move |app| run_send(&app, handler, payload)),
        Some(Handler::Invoke(handler)) => Box::new(move |app| {
            if let Err(message) = guarded(|| handler(&app, payload)).and_then(|result| result) {
                app.log(&format!("{name}: {message}"));
            }
        }),
    };
    let ticket = app.jobs.ticket();
    let other = app.clone();
    let started = std::thread::Builder::new()
        .name(channel.to_string())
        .spawn(move || {
            ticket.apply();
            thread(other);
        });
    if let Err(error) = started {
        report_panic(app, error.to_string());
    }
}

/// Read a payload; the types of `crate::types` accept what the page sends.
pub fn parse<T: DeserializeOwned>(payload: Value) -> Result<T, String> {
    serde_json::from_value(payload).map_err(|error| format!("Invalid request: {error}"))
}

/// Turn a result of an invoke handler into the value for the page.
pub fn answer<T: Serialize>(result: T) -> Result<Value, String> {
    serde_json::to_value(result).map_err(|error| error.to_string())
}

/// The rule of version 2: the page stays locked until a command reports, so it
/// reports exactly one of done or error, and nothing when it was stopped. Make
/// one with `run_command`.
pub struct Outcome<'a> {
    app: &'a Arc<App>,
    job: Option<Arc<JobContext>>,
    settled: bool,
}

impl Outcome<'_> {
    /// Start the job of the command, after the input was checked.
    pub fn start(&mut self, kind: JobKind) -> Arc<JobContext> {
        let job = self.app.jobs.start(kind);
        self.job = Some(job.clone());
        job
    }

    /// Report success. Ignored after a report, or when the job was stopped;
    /// commands that report a result also when stopped use `App::emit`.
    pub fn done(&mut self, channel: &str, data: impl Serialize) {
        let stopped = self.job.as_ref().is_some_and(|job| job.stopped());
        if !std::mem::replace(&mut self.settled, true) && !stopped {
            self.app.emit(channel, data);
        }
    }

    /// Report an error as `UPSCAYL_ERROR`. Ignored after a report, or when the
    /// job was stopped.
    pub fn fail(&mut self, message: impl Into<String>) {
        if std::mem::replace(&mut self.settled, true) {
            return;
        }
        if let Some(job) = &self.job {
            self.app.jobs.finish(job);
            if job.stopped() {
                return;
            }
        }
        self.app.taskbar(self.job.as_deref(), None);
        let message = message.into();
        self.app.log(&format!("❌ Command failed: {message}"));
        self.app.emit(channels::UPSCAYL_ERROR, message);
    }

    /// The command reported by itself.
    pub fn settle(&mut self) {
        self.settled = true;
    }
}

/// Run a command: an `Err` or a panic is reported once, and the job is finished
/// and the taskbar cleared at the end.
pub fn run_command(app: &Arc<App>, work: impl FnOnce(&mut Outcome) -> crate::Result<()>) {
    let mut outcome = Outcome {
        app,
        job: None,
        settled: false,
    };
    match guarded(|| work(&mut outcome)) {
        Ok(Ok(())) => {
            let stopped = outcome.job.as_ref().is_some_and(|job| job.stopped());
            if !outcome.settled && !stopped {
                outcome.fail("The command ended without a result.");
            }
        }
        Ok(Err(Error::Stopped)) => {}
        Ok(Err(error)) => outcome.fail(error.to_string()),
        Err(message) => outcome.fail(message),
    }
    if let Some(job) = outcome.job.take() {
        app.jobs.finish(&job);
        app.taskbar(Some(&job), None);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{self, Call, TempFolder};

    fn errors(host: &testing::RecordingHost) -> Vec<Value> {
        host.events(channels::UPSCAYL_ERROR)
    }

    #[test]
    fn exactly_one_outcome_is_reported() {
        let folder = TempFolder::new("outcome");
        let (app, host) = testing::app(folder.path());

        run_command(&app, |out| {
            out.done(channels::UPSCAYL_DONE, "a.png");
            out.fail("late");
            Err(Error::failed("later"))
        });
        assert_eq!(host.events(channels::UPSCAYL_DONE), [json!("a.png")]);
        assert!(errors(&host).is_empty());

        host.clear();
        run_command(&app, |out| {
            out.start(JobKind::Interactive);
            panic!("boom");
        });
        assert_eq!(errors(&host), [json!("boom")]);
        assert!(!app.jobs.has_active(JobKind::Interactive));
        assert_eq!(host.calls().last(), Some(&Call::Taskbar(None)));

        host.clear();
        run_command(&app, |out| {
            out.start(JobKind::Interactive);
            app.jobs.stop(JobKind::Interactive);
            out.done(channels::UPSCAYL_DONE, "b.png");
            Err(Error::failed("killed"))
        });
        assert!(errors(&host).is_empty() && host.events(channels::UPSCAYL_DONE).is_empty());
    }

    #[test]
    fn unknown_channels_and_panics_are_errors() {
        let folder = TempFolder::new("dispatch");
        let (app, host) = testing::app(folder.path());
        assert_eq!(
            app.invoke("nothing", Value::Null),
            Err("Unknown channel: nothing".into())
        );
        app.send("nothing", Value::Null);
        assert!(errors(&host).is_empty());

        let mut table = Table::new();
        table
            .0
            .insert("boom", Handler::Invoke(|_, _| panic!("{}", "kaputt")));
        table
            .0
            .insert("boom2", Handler::Send(|_, _| panic!("kaputt2")));
        assert_eq!(
            invoke(&app, &table, "boom", Value::Null),
            Err("kaputt".into())
        );
        send(&app, &table, "boom2", Value::Null);
        assert_eq!(host.wait_for(channels::UPSCAYL_ERROR), json!("kaputt2"));
    }
}
