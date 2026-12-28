//! The only way out of the core: the shell, the command line and the tests each
//! implement `Host`.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub trait Host: Send + Sync + 'static {
    /// Send an event to the page. Dropped silently if the window is gone.
    fn event(&self, channel: &str, data: Value);
    /// Progress on the taskbar from 0 to 1; `None` turns it off.
    fn taskbar(&self, fraction: Option<f64>);
    /// A system notification. The core has already checked the "off" setting;
    /// failures are ignored.
    fn notify(&self, title: &str, body: &str);
    /// Write to the log file and send the LOG event. Never panics.
    fn log(&self, line: &str);
    /// The page may load this file.
    fn allow_file(&self, path: &Path);
    /// A file or folder dialog. Blocks; empty if it was cancelled.
    fn pick(&self, request: PickRequest) -> Vec<PathBuf>;
    /// A modal error box.
    fn message(&self, title: &str, text: &str);
    /// A modal question with these buttons. Blocks; the index of the chosen one,
    /// the last one if the box was closed or nothing can be asked.
    fn ask(&self, _title: &str, _text: &str, buttons: &[&str]) -> usize {
        buttons.len().saturating_sub(1)
    }
    /// Show a folder in the file manager. The core has checked that it is one.
    fn open_path(&self, path: &Path);
    /// Show a file selected in its folder.
    fn reveal(&self, path: &Path);
    /// Open a link in the browser. The core has checked the scheme.
    fn open_url(&self, url: &str);
    /// End the app, for the updater.
    fn exit(&self);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PickKind {
    #[default]
    File,
    Files,
    Folder,
}

#[derive(Debug, Clone, Default)]
pub struct PickRequest {
    pub kind: PickKind,
    pub title: Option<String>,
    /// Name of the filter and the extensions without dots.
    pub filter: Option<(String, Vec<String>)>,
    pub start: Option<PathBuf>,
}
