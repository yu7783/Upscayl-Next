//! Files and folders given to the app: on the command line, by Explorer or by a
//! second start. Explorer starts the app once per selected file, almost at the
//! same time, so they are collected.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::channels;
use crate::jobs::lock;
use crate::output::resolve_path;
use crate::types::OpenedPath;
use crate::App;

const SAME_SELECTION: Duration = Duration::from_secs(2);
const DELIVERY_DELAY: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Selection {
    items: Vec<OpenedPath>,
    added: Option<Instant>,
    /// The page asked once, so it listens.
    page_ready: bool,
    /// Counts additions, so that only the last one delivers.
    round: u64,
}

#[derive(Default)]
pub(crate) struct Opened(Mutex<Selection>);

/// The existing files and folders among the arguments. The first argument is the
/// program.
pub fn parse(args: &[String], cwd: &Path) -> Vec<OpenedPath> {
    args.iter()
        .skip(1)
        .filter(|arg| !arg.is_empty() && !arg.starts_with('-'))
        .filter_map(|arg| {
            let path = resolve_path(&cwd.join(arg));
            let is_folder = std::fs::metadata(&path).ok()?.is_dir();
            Some(OpenedPath {
                path: path.to_string_lossy().into_owned(),
                is_folder,
            })
        })
        .collect()
}

impl Opened {
    pub(crate) fn add(&self, app: &Arc<App>, items: Vec<OpenedPath>) {
        if items.is_empty() {
            return;
        }
        for item in items.iter().filter(|item| !item.is_folder) {
            app.allow_file(Path::new(&item.path));
        }
        let round = {
            let mut selection = lock(&self.0);
            let old = selection
                .added
                .is_none_or(|at| at.elapsed() > SAME_SELECTION);
            if old && selection.page_ready {
                selection.items.clear();
            }
            selection.added = Some(Instant::now());
            for item in items {
                if !selection.items.iter().any(|known| known.path == item.path) {
                    selection.items.push(item);
                }
            }
            selection.round += 1;
            selection.round
        };
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(DELIVERY_DELAY);
            let selection = lock(&app.opened.0);
            if selection.page_ready && selection.round == round {
                app.emit(channels::OPEN_PATHS, &selection.items);
            }
        });
    }

    /// Called by the page once it can show files.
    pub(crate) fn take(&self) -> Vec<OpenedPath> {
        let mut selection = lock(&self.0);
        selection.page_ready = true;
        selection.items.clone()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::testing::{self, TempFolder};

    #[test]
    fn a_selection_is_collected_and_delivered_once() {
        let folder = TempFolder::new("opened");
        let (app, host) = testing::app(folder.path());
        for name in ["a.png", "b.png"] {
            std::fs::write(folder.path().join(name), "x").unwrap();
        }
        let args = |names: &[&str]| -> Vec<String> {
            std::iter::once("app.exe")
                .chain(names.iter().copied())
                .map(String::from)
                .collect()
        };
        app.opened(&args(&["a.png", "--flag", "gone.png"]), folder.path());
        // Not before the page has asked.
        let first = app.invoke(channels::GET_OPENED_PATHS, Value::Null).unwrap();
        assert_eq!(first.as_array().unwrap().len(), 1);
        app.opened(&args(&["b.png", "a.png", "."]), folder.path());
        let delivered = host.wait_for(channels::OPEN_PATHS);
        let paths: Vec<_> = delivered.as_array().unwrap().iter().collect();
        assert_eq!(paths.len(), 3);
        assert_eq!(
            paths[0],
            &json!({"path": folder.path().join("a.png").to_str().unwrap(), "isFolder": false})
        );
        assert_eq!(paths[2]["isFolder"], true);
    }
}
