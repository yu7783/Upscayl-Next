//! What the core can ask of the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{
    DialogExt, FileDialogBuilder, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tauri_plugin_notification::NotificationExt;
use upn_core::{Host, PickKind, PickRequest};

use crate::logfile::LogFile;
use crate::shell;

pub struct ShellHost {
    pub app: AppHandle,
    pub log: Arc<LogFile>,
}

impl ShellHost {
    fn file_dialog(&self, request: &PickRequest) -> FileDialogBuilder<tauri::Wry> {
        let mut dialog = self.app.dialog().file();
        if let Some(window) = shell::main_window(&self.app) {
            dialog = dialog.set_parent(&window);
        }
        if let Some(title) = &request.title {
            dialog = dialog.set_title(title);
        }
        if let Some((name, extensions)) = &request.filter {
            let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(name, &extensions);
        }
        // The last choice can be a file: the dialog then starts beside it.
        let start = request.start.as_deref().and_then(|start| {
            if start.is_dir() {
                Some(start)
            } else {
                start.parent().filter(|parent| parent.is_dir())
            }
        });
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog
    }
}

impl Host for ShellHost {
    fn event(&self, channel: &str, data: Value) {
        let message = json!({ "channel": channel, "data": data });
        // Fails only when the window is gone.
        let _ = self.app.emit_to(shell::MAIN, "upn", message);
    }

    fn taskbar(&self, fraction: Option<f64>) {
        if let Some(window) = shell::main_window(&self.app) {
            let status = match fraction {
                Some(_) => ProgressBarStatus::Normal,
                None => ProgressBarStatus::None,
            };
            let _ = window.set_progress_bar(ProgressBarState {
                status: Some(status),
                progress: fraction.map(|done| (done.clamp(0.0, 1.0) * 100.0).round() as u64),
            });
        }
    }

    fn notify(&self, title: &str, body: &str) {
        let notification = self.app.notification().builder().title(title).body(body);
        if let Err(error) = notification.show() {
            self.log.write(&format!("notification failed: {error}"));
        }
    }

    fn log(&self, line: &str) {
        self.log.write(line);
        // The LOG channel of the page.
        self.event("Log", Value::from(line));
    }

    fn allow_file(&self, path: &Path) {
        if let Err(error) = self.app.asset_protocol_scope().allow_file(path) {
            self.log
                .write(&format!("cannot show {}: {error}", path.display()));
        }
    }

    fn pick(&self, request: PickRequest) -> Vec<PathBuf> {
        let dialog = self.file_dialog(&request);
        let chosen = match request.kind {
            PickKind::File => dialog.blocking_pick_file().map(|path| vec![path]),
            PickKind::Files => dialog.blocking_pick_files(),
            PickKind::Folder => dialog.blocking_pick_folder().map(|path| vec![path]),
        };
        chosen
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| path.into_path().ok())
            .collect()
    }

    fn message(&self, title: &str, text: &str) {
        let mut dialog = self
            .app
            .dialog()
            .message(text)
            .title(title)
            .kind(MessageDialogKind::Error)
            .buttons(MessageDialogButtons::OkCustom("Close".into()));
        if let Some(window) = shell::main_window(&self.app) {
            dialog = dialog.parent(&window);
        }
        // Not waited for: this may be the window thread.
        dialog.show(|_| {});
    }

    fn ask(&self, title: &str, text: &str, buttons: &[&str]) -> usize {
        let last = buttons.len().saturating_sub(1);
        let choices = match *buttons {
            [first, second] => MessageDialogButtons::OkCancelCustom(first.into(), second.into()),
            [first, second, third] => {
                MessageDialogButtons::YesNoCancelCustom(first.into(), second.into(), third.into())
            }
            _ => return last,
        };
        let mut dialog = self
            .app
            .dialog()
            .message(text)
            .title(title)
            .kind(MessageDialogKind::Info)
            .buttons(choices);
        if let Some(window) = shell::main_window(&self.app) {
            dialog = dialog.parent(&window);
        }
        // Waits: only the threads of the core ask.
        match dialog.blocking_show_with_result() {
            MessageDialogResult::Yes | MessageDialogResult::Ok => 0,
            MessageDialogResult::No => 1,
            MessageDialogResult::Cancel => last,
            MessageDialogResult::Custom(label) => buttons
                .iter()
                .position(|button| *button == label)
                .unwrap_or(last),
        }
    }

    fn open_path(&self, path: &Path) {
        if let Err(error) = tauri_plugin_opener::open_path(path, None::<&str>) {
            self.log
                .write(&format!("cannot open {}: {error}", path.display()));
        }
    }

    fn reveal(&self, path: &Path) {
        if let Err(error) = tauri_plugin_opener::reveal_item_in_dir(path) {
            self.log
                .write(&format!("cannot show {}: {error}", path.display()));
        }
    }

    fn open_url(&self, url: &str) {
        if let Err(error) = tauri_plugin_opener::open_url(url, None::<&str>) {
            self.log.write(&format!("cannot open {url}: {error}"));
        }
    }

    fn exit(&self) {
        shell::shut_down(&self.app);
    }
}
