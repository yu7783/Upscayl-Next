//! Everything Upscayl-Next does; knows neither Tauri nor a window.
//!
//! # For those who add features
//!
//! * A command or request from the page is a `dispatch::Handler` that your area
//!   lists in its `handlers()` (`images`, `video`, `tools`). No shared file has
//!   to change. State of your own lives in `App::state::<T>()`.
//! * A command that the page waits for runs in `dispatch::run_command`, which
//!   reports exactly one of done or error, and nothing after a stop:
//!   ```text
//!   run_command(app, |out| {
//!       let request: ImageUpscaylPayload = parse(payload).map_err(Error::Failed)?;
//!       // checks, then:
//!       let job = out.start(JobKind::Interactive);
//!       let result = app.upscalers.picture(&job, &image, &model, &options, &mut |p| ..)?;
//!       out.done(channels::UPSCAYL_DONE, path);
//!       Ok(())
//!   })
//!   ```
//! * One picture, whatever the runtime: `models::locate`, then
//!   `upscale::Upscalers::picture` (`App::upscalers`). Pixels in, pixels out;
//!   reading, writing and metadata are the caller's.
//! * Video frames: `upscale::Upscalers::frames`, then `Frames::process` per
//!   frame. It fails with `Error::Unsupported` for models that upn-engine cannot
//!   run; process folders of frame files with `fallback::run` then.
//! * upscayl-bin and Python on files or folders: `fallback::run`.
//! * Child processes: `process` (`command`, `run`, `stream`, `find_executable`,
//!   `system_tool`, `adopt` for processes started elsewhere).
//! * Result files: `output` (`resolve_output`, `unique_path`, `Staged`,
//!   `App::temp`).
//! * Tests: `testing::app` and `testing::RecordingHost`.

pub mod channels;
pub mod content;
pub mod dispatch;
pub mod effort;
mod error;
pub mod estimate;
pub mod fallback;
pub mod family;
mod foundation;
pub mod gpu;
pub mod host;
pub mod images;
pub mod jobs;
pub mod links;
pub mod mix;
pub mod models;
pub mod opened;
pub mod output;
pub mod paths;
pub mod pixels;
pub mod preview;
pub mod process;
pub mod store;
mod system;
pub mod testing;
pub mod tools;
pub mod types;
pub mod upscale;
pub mod video;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

pub use error::{Error, Result};
pub use host::{Host, PickKind, PickRequest};
pub use paths::Paths;
pub use pixels::Pixels;

use jobs::{lock, JobContext, Jobs};

type QuitStep = Box<dyn FnOnce() + Send>;

pub struct App {
    host: Arc<dyn Host>,
    pub paths: Paths,
    pub jobs: Jobs,
    pub store: store::Store,
    /// Temporary folders, removed at quit.
    pub temp: output::TempDirs,
    pub upscalers: upscale::Upscalers,
    opened: opened::Opened,
    table: dispatch::Table,
    state: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    quit_steps: Mutex<Vec<QuitStep>>,
    quitting: AtomicBool,
}

impl App {
    pub fn new(host: Arc<dyn Host>, paths: Paths) -> Arc<App> {
        let temp = output::TempDirs::default();
        let app = Arc::new(App {
            host,
            jobs: Jobs::default(),
            store: store::Store::open(&paths.data),
            upscalers: upscale::Upscalers::new(paths.clone(), temp.clone()),
            temp,
            paths,
            opened: opened::Opened::default(),
            table: dispatch::Table::new(),
            state: Mutex::default(),
            quit_steps: Mutex::default(),
            quitting: AtomicBool::new(false),
        });
        // Before the page can ask for its settings.
        tools::first_start(&app);
        app
    }

    /// Answer a request of the page. Blocks until the answer is there.
    pub fn invoke(
        self: &Arc<Self>,
        channel: &str,
        payload: Value,
    ) -> std::result::Result<Value, String> {
        dispatch::invoke(self, &self.table, channel, payload)
    }

    /// Start a command of the page and return at once.
    pub fn send(self: &Arc<Self>, channel: &str, payload: Value) {
        dispatch::send(self, &self.table, channel, payload);
    }

    /// Files from the command line, Explorer or a second start. The first
    /// argument is the program; `cwd` resolves relative ones.
    pub fn opened(self: &Arc<Self>, args: &[String], cwd: &Path) {
        self.opened.add(self, opened::parse(args, cwd));
    }

    /// `{platform, release, arch, model, cpuCount, gpu?}`.
    pub fn system_info() -> Value {
        system::info()
    }

    /// Stop all jobs, which kills their children, run the clean up of the areas
    /// and remove the temporary folders. Takes a bounded time.
    pub fn quit(&self) {
        if self.quitting.swap(true, Ordering::SeqCst) {
            return;
        }
        // Every step runs even if another fails.
        let run = |step: QuitStep| drop(catch_unwind(AssertUnwindSafe(step)));
        let _ = catch_unwind(AssertUnwindSafe(|| self.jobs.close()));
        let steps = std::mem::take(&mut *lock(&self.quit_steps));
        steps.into_iter().for_each(run);
        self.temp.remove_all();
    }

    /// Do this when the app quits, after the jobs were stopped.
    pub fn on_quit(&self, step: impl FnOnce() + Send + 'static) {
        lock(&self.quit_steps).push(Box::new(step));
    }

    /// The one value of this type, made on first use: the queue, the state of an
    /// installation and the like.
    pub fn state<T: Default + Send + Sync + 'static>(&self) -> Arc<T> {
        let mut state = lock(&self.state);
        let value = state
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Arc::new(T::default()));
        value
            .clone()
            .downcast::<T>()
            .unwrap_or_else(|_| Arc::new(T::default()))
    }

    pub fn host(&self) -> &dyn Host {
        self.host.as_ref()
    }

    /// Send an event to the page.
    pub fn emit(&self, channel: &str, data: impl Serialize) {
        match serde_json::to_value(data) {
            Ok(data) => self.host.event(channel, data),
            Err(error) => self.log(&format!("Cannot send {channel}: {error}")),
        }
    }

    pub fn log(&self, line: &str) {
        self.host.log(line);
    }

    /// Taskbar progress of a job (`None` turns it off). Ignored when a newer job
    /// of its kind took over; queue jobs show none in version 2, so do not call
    /// it for them.
    pub fn taskbar(&self, job: Option<&JobContext>, fraction: Option<f64>) {
        if !job.is_some_and(JobContext::superseded) {
            self.host.taskbar(fraction);
        }
    }

    /// A notification, unless they are switched off.
    pub fn notify(&self, title: &str, body: &str) {
        if !self.store.notifications_off() {
            self.host.notify(title, body);
        }
    }

    /// Let the page load this file, for results and chosen files.
    pub fn allow_file(&self, path: &Path) {
        self.host.allow_file(path);
    }
}
