//! The channels that belong to no area: stopping, settings, opened files and
//! showing files in the file manager.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::channels;
use crate::dispatch::Handler;
use crate::jobs::JobKind;
use crate::App;

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// Stops what the main button started, not the queue and not previews.
fn stop(app: &Arc<App>, _: Value) {
    app.jobs.stop(JobKind::Interactive);
    app.host().taskbar(None);
    app.emit(channels::STOPPED, Value::Null);
}

/// The settings of the page: `{key: string}`.
fn settings(app: &Arc<App>, _: Value) -> Result<Value, String> {
    Ok(Value::Object(app.store.ui()))
}

/// `{key, value: string or null}`; key null clears everything. Saved before
/// `send` returns, so that a page that sends and then reloads reads it again.
fn set_setting(app: &Arc<App>, payload: Value) {
    let key = payload["key"].as_str();
    if let Err(error) = app.store.set_ui(key, payload["value"].as_str()) {
        app.log(&format!("Could not save the settings: {error}"));
    }
}

fn set_notifications(app: &Arc<App>, payload: Value) {
    let off = json!(payload == Value::Bool(true)).to_string();
    if let Err(error) = app.store.set_ui(Some("turnOffNotifications"), Some(&off)) {
        app.log(&format!("Could not save the settings: {error}"));
    }
}

fn opened_paths(app: &Arc<App>, _: Value) -> Result<Value, String> {
    crate::dispatch::answer(app.opened.take())
}

/// Opening a file would start its program, so only folders pass.
fn open_folder(app: &Arc<App>, payload: Value) {
    if let Some(path) = text(&payload).map(Path::new).filter(|p| p.is_dir()) {
        app.host().open_path(path);
    }
}

fn reveal(app: &Arc<App>, payload: Value) {
    if let Some(path) = text(&payload) {
        app.host().reveal(Path::new(path));
    }
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::STOP, Handler::Now(stop)),
        (channels::UI_SETTINGS_GET, Handler::Invoke(settings)),
        (channels::UI_SETTINGS_SET, Handler::Now(set_setting)),
        (
            channels::SET_TURN_OFF_NOTIFICATIONS,
            Handler::Now(set_notifications),
        ),
        (channels::GET_OPENED_PATHS, Handler::Invoke(opened_paths)),
        (channels::OPEN_FOLDER, Handler::Now(open_folder)),
        (channels::OPEN_FILE_LOCATION, Handler::Now(reveal)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Call, TempFolder};

    /// The process ends right after `quit`: what a stopped job still has to
    /// clean up must be done by then.
    #[test]
    fn quit_waits_until_stopped_jobs_have_cleaned_up() {
        let folder = TempFolder::new("quit");
        let (app, _host) = testing::app(folder.path());
        let half = folder.path().join("half.mp4");
        let job = app.jobs.start(JobKind::Interactive);
        let file = half.clone();
        std::fs::write(&file, "x").unwrap();
        let worker = std::thread::spawn(move || {
            while !job.stopped() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::remove_file(file).unwrap();
        });
        app.quit();
        assert!(!half.exists());
        worker.join().unwrap();
    }

    #[test]
    fn stop_settings_and_folders() {
        let folder = TempFolder::new("foundation");
        let (app, host) = testing::app(folder.path());
        let job = app.jobs.start(JobKind::Interactive);
        let queued = app.jobs.start(JobKind::Queue);
        app.send(channels::STOP, Value::Null);
        assert!(job.stopped() && !queued.stopped());
        assert_eq!(host.events(channels::STOPPED), [Value::Null]);

        let set = json!({"key": "theme", "value": "dark"});
        app.invoke(channels::UI_SETTINGS_SET, set).unwrap();
        app.send(channels::SET_TURN_OFF_NOTIFICATIONS, json!(true));
        // Sent, so there at once.
        app.send(
            channels::UI_SETTINGS_SET,
            json!({"key": "language", "value": "\"ja\""}),
        );
        assert_eq!(app.store.language(), "ja");
        app.send(channels::UI_SETTINGS_SET, json!({"key": "language"}));
        let ui = app.invoke(channels::UI_SETTINGS_GET, Value::Null).unwrap();
        assert_eq!(ui, json!({"theme": "dark", "turnOffNotifications": "true"}));
        host.clear();
        app.notify("t", "b");
        assert!(host.calls().is_empty());

        // "only existing folders are opened" of version 2.
        let file = folder.path().join("x.exe");
        std::fs::write(&file, "x").unwrap();
        app.send(channels::OPEN_FOLDER, json!(file.to_str()));
        app.send(channels::OPEN_FOLDER, json!(folder.path().to_str()));
        assert_eq!(host.calls(), [Call::OpenPath(folder.path().into())]);
    }
}
