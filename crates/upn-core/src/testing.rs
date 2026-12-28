//! Help for tests, also those of crates that use the core: a host that records,
//! temporary folders and an app on top of them. Nothing here touches real user
//! data.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::host::{Host, PickRequest};
use crate::jobs::lock;
use crate::paths::Paths;
use crate::App;

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Event(String, Value),
    Taskbar(Option<f64>),
    Notify(String, String),
    Log(String),
    AllowFile(PathBuf),
    Pick(Option<String>),
    Message(String, String),
    /// Title, text and buttons of a question.
    Ask(String, String, Vec<String>),
    OpenPath(PathBuf),
    Reveal(PathBuf),
    OpenUrl(String),
    Exit,
}

/// Remembers every call.
#[derive(Default)]
pub struct RecordingHost {
    calls: Mutex<Vec<Call>>,
    added: Condvar,
    /// Answers of the next dialogs, the first one first; then "cancelled".
    picks: Mutex<Vec<Vec<PathBuf>>>,
    /// Buttons chosen in the next questions; then the last button.
    answers: Mutex<Vec<usize>>,
}

impl RecordingHost {
    fn record(&self, call: Call) {
        lock(&self.calls).push(call);
        self.added.notify_all();
    }

    pub fn calls(&self) -> Vec<Call> {
        lock(&self.calls).clone()
    }

    /// Forget what happened so far.
    pub fn clear(&self) {
        lock(&self.calls).clear();
    }

    /// The data of every event of this channel.
    pub fn events(&self, channel: &str) -> Vec<Value> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Event(name, data) if name == channel => Some(data),
                _ => None,
            })
            .collect()
    }

    /// The first event of this channel, waiting for it; panics after 20 s.
    pub fn wait_for(&self, channel: &str) -> Value {
        let limit = Instant::now() + Duration::from_secs(20);
        let mut calls = lock(&self.calls);
        loop {
            let found = calls.iter().find_map(|call| match call {
                Call::Event(name, data) if name == channel => Some(data.clone()),
                _ => None,
            });
            if let Some(data) = found {
                return data;
            }
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no event \"{channel}\": {:?}", *calls);
            calls = self
                .added
                .wait_timeout(calls, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    pub fn answer_ask(&self, button: usize) {
        lock(&self.answers).push(button);
    }

    pub fn answer_pick(&self, paths: Vec<PathBuf>) {
        lock(&self.picks).push(paths);
    }
}

impl Host for RecordingHost {
    fn event(&self, channel: &str, data: Value) {
        self.record(Call::Event(channel.to_string(), data));
    }
    fn taskbar(&self, fraction: Option<f64>) {
        self.record(Call::Taskbar(fraction));
    }
    fn notify(&self, title: &str, body: &str) {
        self.record(Call::Notify(title.into(), body.into()));
    }
    fn log(&self, line: &str) {
        self.record(Call::Log(line.into()));
    }
    fn allow_file(&self, path: &Path) {
        self.record(Call::AllowFile(path.into()));
    }
    fn pick(&self, request: PickRequest) -> Vec<PathBuf> {
        self.record(Call::Pick(request.title));
        let mut picks = lock(&self.picks);
        if picks.is_empty() {
            Vec::new()
        } else {
            picks.remove(0)
        }
    }
    fn message(&self, title: &str, text: &str) {
        self.record(Call::Message(title.into(), text.into()));
    }
    fn ask(&self, title: &str, text: &str, buttons: &[&str]) -> usize {
        let names = buttons.iter().map(|b| b.to_string()).collect();
        self.record(Call::Ask(title.into(), text.into(), names));
        let mut answers = lock(&self.answers);
        if answers.is_empty() {
            buttons.len().saturating_sub(1)
        } else {
            answers.remove(0)
        }
    }
    fn open_path(&self, path: &Path) {
        self.record(Call::OpenPath(path.into()));
    }
    fn reveal(&self, path: &Path) {
        self.record(Call::Reveal(path.into()));
    }
    fn open_url(&self, url: &str) {
        self.record(Call::OpenUrl(url.into()));
    }
    fn exit(&self) {
        self.record(Call::Exit);
    }
}

/// An empty folder of its own, removed when dropped.
pub struct TempFolder(PathBuf);

impl TempFolder {
    pub fn new(name: &str) -> TempFolder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::SeqCst);
        let id = std::process::id();
        let path = std::env::temp_dir().join(format!("upn-test-{id}-{number}-{name}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a folder for the test");
        TempFolder(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Data and temporary files below `root`, the resources of the repository.
pub fn paths(root: &Path) -> Paths {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/upn-core is two folders down");
    Paths {
        data: root.join("data"),
        resources: repository.join("resources"),
        temp: root.join("temp"),
        exe: std::env::current_exe().unwrap_or_default(),
    }
}

/// An app on a recording host. No GPU tuning, and no upscayl-bin or Python
/// unless the test sets them with `upscalers.set_tools`.
pub fn app(root: &Path) -> (Arc<App>, Arc<RecordingHost>) {
    let host = Arc::new(RecordingHost::default());
    let app = App::new(host.clone(), paths(root));
    app.upscalers.set_tuning(false);
    app.upscalers.set_tools(crate::fallback::Tools::default());
    (app, host)
}

/// A program to stand in for upscayl-bin: a batch file on Windows (`windows`),
/// a shell script elsewhere (`unix`). Its arguments are those of upscayl-bin,
/// so `%~2` or `$2` is the input and `%~4` or `$4` the output.
pub fn script(folder: &Path, name: &str, windows: &str, unix: &str) -> PathBuf {
    let (file, text) = if cfg!(windows) {
        (format!("{name}.cmd"), format!("@echo off\r\n{windows}\r\n"))
    } else {
        (name.to_string(), format!("#!/bin/sh\n{unix}\n"))
    };
    let path = folder.join(file);
    std::fs::write(&path, text).expect("the script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("make the script runnable");
    }
    path
}
