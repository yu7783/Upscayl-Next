//! What the page can call. No logic here: see `upn-core`.

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use upn_core::App;

use crate::logfile::LogFile;
use crate::shell;

/// Runs blocking work away from the window thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn ipc_invoke(
    core: State<'_, Arc<App>>,
    channel: String,
    payload: Value,
) -> Result<Value, String> {
    let core = core.inner().clone();
    blocking(move || core.invoke(&channel, payload)).await
}

#[tauri::command]
pub fn ipc_send(core: State<'_, Arc<App>>, channel: String, payload: Value) {
    core.send(&channel, payload);
}

#[tauri::command]
pub async fn system_info() -> Result<Value, String> {
    blocking(|| Ok(App::system_info())).await
}

#[tauri::command]
pub fn open_external(url: String) {
    if let Ok(url) = url.parse() {
        shell::open_in_browser(&url);
    }
}

/// A line of the page for the log file. Not sent back as an event: the page
/// logs what it receives.
#[tauri::command]
pub fn page_log(log: State<'_, Arc<LogFile>>, line: String) {
    log.write(&format!("page: {line}"));
}

/// Saves a text where the user says. False if the dialog was cancelled.
#[tauri::command]
pub async fn save_text_file(app: AppHandle, name: String, text: String) -> Result<bool, String> {
    blocking(move || {
        let mut dialog = app.dialog().file().set_file_name(&name);
        if let Some((_, extension)) = name.rsplit_once('.') {
            dialog = dialog.add_filter(extension.to_uppercase(), &[extension]);
        }
        if let Some(window) = shell::main_window(&app) {
            dialog = dialog.set_parent(&window);
        }
        let Some(chosen) = dialog.blocking_save_file() else {
            return Ok(false);
        };
        let path = chosen.into_path().map_err(|error| error.to_string())?;
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        Ok(true)
    })
    .await
}
