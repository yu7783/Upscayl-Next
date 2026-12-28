//! File and folder dialogs and the pasted picture.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::Value;

use crate::channels;
use crate::dispatch::{answer, Handler};
use crate::jobs::lock;
use crate::types::PasteImagePayload;
use crate::{App, PickKind, PickRequest};

const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "jfif"];
pub(super) const VIDEOS: [&str; 11] = [
    "mp4", "mov", "mkv", "avi", "webm", "m4v", "mpeg", "mpg", "wmv", "flv", "gif",
];

/// Where the dialogs start next time, only for this run.
#[derive(Default)]
pub(super) struct Memory {
    /// The last chosen picture or video.
    pub image: Option<PathBuf>,
    /// The last chosen input or output folder.
    pub batch: Option<PathBuf>,
}

pub(super) type Remembered = Mutex<Memory>;

fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| allowed.contains(&extension.to_ascii_lowercase().as_str()))
}

fn filter(name: &str, extensions: &[&str]) -> Option<(String, Vec<String>)> {
    Some((
        name.into(),
        extensions.iter().map(|e| e.to_string()).collect(),
    ))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn pick_one(app: &App, request: PickRequest) -> Option<PathBuf> {
    let path = app.host().pick(request).into_iter().next()?;
    app.allow_file(&path);
    app.log(&format!("📄 Selected: {}", path.display()));
    Some(path)
}

/// One file of the kinds in `allowed`, or a message that says why not.
fn select_media(
    app: &Arc<App>,
    title: &str,
    name: &str,
    allowed: &[&str],
    invalid: (&str, &str),
) -> Result<Value, String> {
    let memory = app.state::<Remembered>();
    let start = lock(&memory).image.clone();
    let request = PickRequest {
        kind: PickKind::File,
        title: Some(title.into()),
        filter: filter(name, allowed),
        start,
    };
    let Some(path) = app.host().pick(request).into_iter().next() else {
        return Ok(Value::Null);
    };
    if !has_extension(&path, allowed) {
        app.host().message(invalid.0, invalid.1);
        return Ok(Value::Null);
    }
    app.allow_file(&path);
    lock(&memory).image = Some(path.clone());
    answer(text(&path))
}

fn select_file(app: &Arc<App>, _: Value) -> Result<Value, String> {
    select_media(
        app,
        "Select Image",
        "Images",
        &IMAGES,
        (
            "Invalid File",
            "The selected file is not a valid image. Make sure you select a PNG, JPG, JFIF or WebP file.",
        ),
    )
}

fn select_video(app: &Arc<App>, _: Value) -> Result<Value, String> {
    select_media(
        app,
        "Select Video",
        "Videos",
        &VIDEOS,
        (
            "Invalid Video",
            "The selected file is not a supported video. Choose an MP4, MOV, MKV, AVI, WEBM, M4V, MPEG, MPG, WMV, FLV or GIF file.",
        ),
    )
}

fn select_videos(app: &Arc<App>, _: Value) -> Result<Value, String> {
    let memory = app.state::<Remembered>();
    let start = lock(&memory).image.clone();
    let mut paths = app.host().pick(PickRequest {
        kind: PickKind::Files,
        title: Some("Select Videos".into()),
        filter: filter("Videos", &VIDEOS),
        start,
    });
    paths.retain(|path| has_extension(path, &VIDEOS));
    paths.iter().for_each(|path| app.allow_file(path));
    if let Some(first) = paths.first() {
        lock(&memory).image = Some(first.clone());
    }
    answer(paths.iter().map(|path| text(path)).collect::<Vec<_>>())
}

fn select_folder(app: &Arc<App>, _: Value) -> Result<Value, String> {
    let memory = app.state::<Remembered>();
    let start = lock(&memory).batch.clone();
    let request = PickRequest {
        kind: PickKind::Folder,
        start,
        ..Default::default()
    };
    let Some(path) = pick_one(app, request) else {
        return Ok(Value::Null);
    };
    lock(&memory).batch = Some(path.clone());
    answer(text(&path))
}

fn select_comic(app: &Arc<App>, _: Value) -> Result<Value, String> {
    let memory = app.state::<Remembered>();
    let start = lock(&memory).batch.clone();
    let request = PickRequest {
        kind: PickKind::File,
        filter: filter("CBZ", &["cbz"]),
        start,
        ..Default::default()
    };
    let Some(path) = pick_one(app, request) else {
        return Ok(Value::Null);
    };
    lock(&memory).batch = path.parent().map(Path::to_path_buf);
    answer(text(&path))
}

/// The name of the clipboard entry, reduced to one harmless file name.
fn file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // A leading drive, "c:x.png", is no part of the name.
    let base = match base.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() && base.len() == name.len() => {
            &base[2..]
        }
        _ => base,
    };
    // ":" would write into a hidden stream of another file on NTFS.
    let safe: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c < ' ' => '_',
            c => c,
        })
        .collect();
    safe.trim_end_matches(['.', ' ']).to_string()
}

/// Write a new file and never replace one the user already has.
fn create_new(folder: &Path, name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    for attempt in 1..=1000 {
        let suffix = if attempt == 1 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let path = folder.join(format!("{stem}{suffix}.{extension}"));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match file {
            Ok(mut file) => {
                if let Err(error) = file.write_all(data) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(error.to_string());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not find a free file name for the pasted image.".into())
}

fn save_pasted(file: &PasteImagePayload) -> Result<PathBuf, String> {
    let name = file_name(&file.name);
    // The declared type says nothing about the file that would be written.
    if !has_extension(Path::new(&name), &IMAGES) {
        return Err("Unsupported Image Format".into());
    }
    let folder = Path::new(&file.path);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(format!(
            "The output path is not a valid folder: {}",
            file.path
        ));
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(file.encoded_buffer.trim())
        .map_err(|_| "The pasted image could not be read.".to_string())?;
    create_new(folder, &name, &data)
}

fn paste_image(app: &Arc<App>, payload: Value) {
    let Ok(file) = serde_json::from_value::<PasteImagePayload>(payload) else {
        return;
    };
    if file.name.is_empty() || file.encoded_buffer.is_empty() {
        return;
    }
    match save_pasted(&file) {
        Ok(path) => {
            app.allow_file(&path);
            app.emit(channels::PASTE_IMAGE_SAVE_SUCCESS, text(&path));
        }
        Err(message) => {
            app.log(&message);
            app.emit(channels::PASTE_IMAGE_SAVE_ERROR, message);
        }
    }
}

pub(super) fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::SELECT_FILE, Handler::Invoke(select_file)),
        (channels::SELECT_VIDEO, Handler::Invoke(select_video)),
        (channels::SELECT_VIDEOS, Handler::Invoke(select_videos)),
        (channels::SELECT_FOLDER, Handler::Invoke(select_folder)),
        (channels::SELECT_COMIC, Handler::Invoke(select_comic)),
        (channels::PASTE_IMAGE, Handler::Send(paste_image)),
    ]
}
