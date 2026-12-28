//! After a ZIP update, or a ZIP unpacked over version 2, the files of the old
//! Electron app are still there. They are removed once per version, and only
//! those that a list names.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use serde_json::json;

use super::update::{install_kind, InstallKind, FILE_LIST};
use crate::App;

const MANIFEST: &str = "resources/upn-manifest.txt";
const LEGACY: &str = "resources/legacy-electron-files.txt";
/// The list that the Setup of version 2 wrote; it knows its own install best.
const OLD_SETUP: &str = "resources/uninstall-manifest.txt";
/// Left behind by the updater of version 2.1.2, which waited for another name.
const MARKER: &str = ".update${UPDATE_STARTED_NAME}";
/// The version whose cleanup was complete.
const DONE: &str = "cleanup-version";
/// Never removed, even when a list names them.
const KEEP: [&str; 6] = [
    "install.json",
    FILE_LIST,
    "uninstall.ps1",
    "uninstall.exe",
    "resources\\app.asar",
    MANIFEST,
];

/// The lines of a list with `\` as separator.
fn lines(path: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.trim_start_matches('\u{feff}')
            .lines()
            .map(|line| line.trim().replace('/', "\\"))
            .filter(|line| !line.is_empty())
            .collect(),
    )
}

/// The entry as a path below the folder; nothing that could leave it, and
/// nothing of the user's.
fn inside(entry: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = entry.split('\\').collect();
    let safe = parts.iter().all(|part| {
        let mut components = Path::new(part).components();
        matches!(components.next(), Some(Component::Normal(_)))
            && components.next().is_none()
            && !part.contains(':')
            // Windows drops these, so ".. " would mean "..".
            && !part.ends_with(['.', ' '])
    });
    let kept = KEEP
        .iter()
        .any(|name| name.replace('/', "\\").eq_ignore_ascii_case(entry))
        || parts
            .iter()
            .any(|part| [".venv", ".update"].contains(&part.to_ascii_lowercase().as_str()));
    (safe && !kept).then(|| parts.iter().collect())
}

/// Delete one listed file and the folders that became empty. False if it is
/// still there.
fn remove(root: &Path, relative: &Path) -> bool {
    let file = root.join(relative);
    let Ok(metadata) = std::fs::symlink_metadata(&file) else {
        return true;
    };
    // A folder of that name is not the file of the list.
    if metadata.is_dir() {
        return true;
    }
    // A junction among the parents must not lead the deletion elsewhere.
    let within = file
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .is_some_and(|parent| parent.starts_with(root));
    if !within {
        return true;
    }
    if std::fs::remove_file(&file).is_err() {
        return false;
    }
    for parent in file.ancestors().skip(1).take_while(|p| *p != root) {
        // Fails for a folder with anything in it.
        if std::fs::remove_dir(parent).is_err() {
            break;
        }
    }
    true
}

/// Clean the folder of a folder or portable install. `local` is
/// `%LOCALAPPDATA%`.
pub fn cleanup(app: &App, install: &Path, registered: bool, local: Option<&Path>) {
    let version = env!("CARGO_PKG_VERSION");
    if app.store.get(DONE) == Some(json!(version))
        || install_kind(install, registered) == InstallKind::Setup
    {
        return;
    }
    let Some(manifest) = lines(&install.join(MANIFEST)).filter(|lines| !lines.is_empty()) else {
        return;
    };
    let Ok(root) = install.canonicalize() else {
        return;
    };
    let list = install.join(FILE_LIST);
    let old = lines(&list).or_else(|| {
        let setup = lines(&install.join(OLD_SETUP)).unwrap_or_default();
        lines(&install.join(LEGACY)).map(|legacy| [legacy, setup].concat())
    });
    let Some(old) = old else {
        return;
    };
    let current: HashSet<String> = manifest.iter().map(|line| line.to_lowercase()).collect();
    let exe = app.paths.exe.file_name().unwrap_or_default();
    let failed: Vec<String> = old
        .into_iter()
        .filter(|entry| !current.contains(&entry.to_lowercase()))
        .filter(|entry| !exe.eq_ignore_ascii_case(entry))
        .filter(|entry| inside(entry).is_some_and(|path| !remove(&root, &path)))
        .collect();
    let _ = std::fs::remove_file(root.join(MARKER));
    // Downloads of version 2, about 300 MB.
    let _ = std::fs::remove_dir_all(app.paths.data.join("updates"));
    if let Some(local) = local {
        let _ = std::fs::remove_dir_all(local.join("upscayl-next-updater"));
    }
    if list.is_file() {
        let merged = super::update::merge_file_lists(&failed.join("\n"), &manifest).join("\r\n");
        if let Err(error) = std::fs::write(&list, format!("\u{feff}{merged}\r\n")) {
            app.log(&format!("⚠️ Could not write the list of files: {error}"));
            return;
        }
    }
    super::explorer::update_uninstaller(app, install);
    if failed.is_empty() {
        if let Err(error) = app.store.set(DONE, Some(json!(version))) {
            app.log(&format!("Could not save the settings: {error}"));
        }
    } else {
        app.log(&format!(
            "⚠️ {} old files could not be removed; trying again at the next start",
            failed.len()
        ));
    }
}
