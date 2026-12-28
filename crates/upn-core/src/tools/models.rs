//! The custom models folder and the model manager.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::dialogs::Remembered;
use super::download::{self, Web};
use crate::channels;
use crate::dispatch::{answer, Handler};
use crate::jobs::lock;
use crate::models::{file_support, ModelEngine};
use crate::types::{CatalogModelStatus, ModelManagerListResponse, ModelManagerProgressInfo};
use crate::{App, PickKind, PickRequest};

/// The data of `common/model-catalog.ts`; a test keeps the two equal.
pub const CATALOG: &str = include_str!("model-catalog.json");

const NOT_VALID: &str = "The selected folder does not contain valid model files. Make sure you select a folder with NCNN (.param/.bin), ONNX (.onnx) or PyTorch (.pth/.pt/.ckpt/.safetensors) models.";

/// The network of the downloads; tests answer themselves.
#[derive(Default)]
pub(super) struct Net(Mutex<Option<Web>>);

/// Replace the network, for tests.
pub fn set_web(app: &App, web: Web) {
    *lock(&app.state::<Net>().0) = Some(web);
}

pub(super) fn web(app: &App) -> Web {
    lock(&app.state::<Net>().0)
        .clone()
        .unwrap_or_else(download::web)
}

/// The id of the model that is being installed.
#[derive(Default)]
struct Installing(Mutex<Option<String>>);

/// The models in a folder. NCNN models are named without the extension, others
/// keep it so that the page shows the right engine.
pub fn list_models(folder: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let file = entry.file_name().to_string_lossy().into_owned();
        let (support, _) = file_support(&file);
        if !support.supported_by_built_in_engine {
            continue;
        }
        let name = match file.rsplit_once('.') {
            Some((stem, _)) if support.engine == ModelEngine::Ncnn && !stem.is_empty() => {
                stem.to_string()
            }
            _ => file,
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn save_folder(app: &App, folder: &Path) {
    let value = json!(folder.to_string_lossy()).to_string();
    if let Err(error) = app.store.set_ui(Some("customModelsPath"), Some(&value)) {
        app.log(&format!("Could not save the settings: {error}"));
    }
}

fn select_folder(app: &Arc<App>, _: Value) -> Result<Value, String> {
    let chosen = app.host().pick(PickRequest {
        kind: PickKind::Folder,
        title: Some("Select Custom Models Folder".into()),
        filter: None,
        start: app.store.custom_models_path(),
    });
    let Some(folder) = chosen.into_iter().next() else {
        return Ok(Value::Null);
    };
    // The rule of version 2, which compared the whole ending of the path.
    if folder.file_name().is_none_or(|name| name != "models") {
        app.host().message(
            "Invalid Folder",
            "Please make sure that the folder name is 'models' and nothing else.",
        );
        return Ok(Value::Null);
    }
    let models = list_models(&folder);
    if models.is_empty() {
        app.host().message("Invalid Folder", NOT_VALID);
        return Ok(Value::Null);
    }
    // Only a usable folder replaces the previous one.
    save_folder(app, &folder);
    lock(&app.state::<Remembered>()).batch = Some(folder.clone());
    app.emit(channels::CUSTOM_MODEL_FILES_LIST, models);
    answer(folder.to_string_lossy())
}

fn models_list(app: &Arc<App>, payload: Value) {
    let Some(folder) = payload.as_str().filter(|path| !path.is_empty()) else {
        return;
    };
    let folder = Path::new(folder);
    // The page sends what it saved, which the settings may not have yet.
    save_folder(app, folder);
    app.emit(channels::CUSTOM_MODEL_FILES_LIST, list_models(folder));
}

/// The saved custom folder, or one in the data folder when it is unavailable (a
/// USB drive that is gone).
fn managed_folder(app: &App) -> Result<PathBuf, String> {
    if let Some(saved) = app.store.custom_models_path() {
        match std::fs::create_dir_all(&saved) {
            Ok(()) => return Ok(saved),
            Err(error) => app.log(&format!(
                "⚠️ The custom models folder is unavailable: {error}"
            )),
        }
    }
    let fallback = app.paths.data.join("custom-models");
    std::fs::create_dir_all(&fallback).map_err(|error| error.to_string())?;
    Ok(fallback)
}

/// The catalogue with what is installed in `folder`.
fn catalog() -> Result<Vec<Value>, String> {
    serde_json::from_str(CATALOG).map_err(|error| error.to_string())
}

fn status(entry: &Value, folder: &Path) -> CatalogModelStatus {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let files: Vec<_> = entry["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| crate::types::CatalogModelFile {
            filename: text(&file["filename"]),
            url: text(&file["url"]),
            sha256: text(&file["sha256"]),
        })
        .collect();
    let installed_files: Vec<String> = files
        .iter()
        .map(|file| folder.join(&file.filename))
        .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    CatalogModelStatus {
        id: text(&entry["id"]),
        name: text(&entry["name"]),
        description: text(&entry["description"]),
        engine: text(&entry["engine"]),
        scale: entry["scale"].as_u64().unwrap_or(4) as u32,
        tags: entry["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect(),
        size_mb: entry["sizeMB"].as_f64().unwrap_or_default(),
        license: text(&entry["license"]),
        homepage: text(&entry["homepage"]),
        installed: installed_files.len() == files.len(),
        files,
        installed_files,
    }
}

fn response(folder: &Path) -> Result<Value, String> {
    answer(ModelManagerListResponse {
        models_dir: folder.to_string_lossy().into_owned(),
        entries: catalog()?
            .iter()
            .map(|entry| status(entry, folder))
            .collect(),
    })
}

fn find(id: &str) -> Result<CatalogModelStatus, String> {
    catalog()?
        .iter()
        .find(|entry| entry["id"] == id)
        .map(|entry| status(entry, Path::new("")))
        .ok_or_else(|| format!("Unknown catalog model: {id}"))
}

fn refresh(app: &App, folder: &Path) {
    save_folder(app, folder);
    app.emit(channels::CUSTOM_MODEL_FILES_LIST, list_models(folder));
}

fn list(app: &Arc<App>, _: Value) -> Result<Value, String> {
    response(&managed_folder(app)?)
}

/// Frees the slot however the installation ends.
struct Slot(Arc<Installing>);

impl Drop for Slot {
    fn drop(&mut self) {
        *lock(&self.0 .0) = None;
    }
}

fn install(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let id = payload.as_str().unwrap_or_default();
    let installing = app.state::<Installing>();
    let entry = {
        let mut current = lock(&installing.0);
        if let Some(other) = &*current {
            return Err(format!(
                "Another model installation is already in progress ({other})."
            ));
        }
        let entry = find(id)?;
        *current = Some(entry.id.clone());
        entry
    };
    let _slot = Slot(installing);
    let folder = managed_folder(app)?;
    app.log(&format!(
        "⬇️ Installing model \"{}\" into {}",
        entry.name,
        folder.display()
    ));
    let web = web(app);
    let total_files = entry.files.len();
    for (index, file) in entry.files.iter().enumerate() {
        let mut shown = None;
        let mut progress = |done: u64, total: u64| {
            let fraction = if total > 0 {
                (done as f64 / total as f64).min(1.0)
            } else {
                0.0
            };
            let percent = ((index as f64 + fraction) / total_files as f64 * 100.0).round() as u32;
            // Every block would flood the page.
            if shown != Some(percent) || done == total {
                shown = Some(percent);
                app.emit(
                    channels::MODEL_MANAGER_PROGRESS,
                    ModelManagerProgressInfo {
                        model_id: entry.id.clone(),
                        file_index: index + 1,
                        total_files,
                        current_file: file.filename.clone(),
                        downloaded_bytes: done,
                        total_bytes: total,
                        percent,
                    },
                );
            }
        };
        download::download_from(
            &web,
            &file.url,
            &folder.join(&file.filename),
            &file.sha256,
            &mut progress,
            &|| app.quitting.load(Ordering::SeqCst),
        )?;
    }
    refresh(app, &folder);
    app.log(&format!("✅ Installed model \"{}\"", entry.name));
    response(&folder)
}

fn delete(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let entry = find(payload.as_str().unwrap_or_default())?;
    let folder = managed_folder(app)?;
    for file in &entry.files {
        let target = folder.join(&file.filename);
        match std::fs::remove_file(&target) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => app.log(&format!(
                "⚠️ Could not delete {}: {error}",
                target.display()
            )),
            _ => {}
        }
    }
    refresh(app, &folder);
    response(&folder)
}

pub(super) fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (
            channels::SELECT_CUSTOM_MODEL_FOLDER,
            Handler::Invoke(select_folder),
        ),
        (channels::GET_MODELS_LIST, Handler::Send(models_list)),
        (channels::MODEL_MANAGER_LIST, Handler::Invoke(list)),
        (channels::MODEL_MANAGER_INSTALL, Handler::Invoke(install)),
        (channels::MODEL_MANAGER_DELETE, Handler::Invoke(delete)),
    ]
}
