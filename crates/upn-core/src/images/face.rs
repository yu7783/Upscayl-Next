//! Face restoration with GFPGAN in the Python backend.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::jobs::JobContext;
use crate::process;
use crate::types::FaceRestoreStatus;
use crate::App;

const UNAVAILABLE: &str = "Face restoration needs the AI backend. \
     Run “Upscayl-Next - Set up AI backend” from the Start menu.";
/// Long enough for the download of the weights on first use.
const LIMIT: Duration = Duration::from_secs(30 * 60);

/// Only a positive answer is kept, so that a later setup is noticed.
#[derive(Default)]
struct Cache(Mutex<Option<FaceRestoreStatus>>);

fn script(app: &App) -> PathBuf {
    app.upscalers
        .tools()
        .native_dir
        .join("upscayl_native")
        .join("face_restore.py")
}

fn unavailable(python: Option<&Path>, message: String) -> FaceRestoreStatus {
    FaceRestoreStatus {
        available: false,
        engines: Vec::new(),
        python_path: python.map(|p| p.to_string_lossy().into_owned()),
        message: Some(message),
    }
}

fn probe(app: &App) -> FaceRestoreStatus {
    let Some(python) = app.upscalers.tools().python else {
        return unavailable(None, UNAVAILABLE.into());
    };
    let script = script(app);
    if !script.is_file() {
        let message = format!("face_restore.py not found at {}", script.display());
        return unavailable(Some(&python), message);
    }
    let mut command = process::command(&python);
    command.arg(&script).arg("--check");
    let answer = process::run(command, Duration::from_secs(10), None)
        .ok()
        .filter(|result| result.status.success())
        .and_then(|result| {
            serde_json::from_str::<serde_json::Value>(result.stdout_text().trim()).ok()
        });
    let Some(answer) = answer else {
        return unavailable(Some(&python), UNAVAILABLE.into());
    };
    let available = answer["available"].as_bool() == Some(true);
    FaceRestoreStatus {
        available,
        engines: answer["engines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(String::from))
            .collect(),
        python_path: Some(
            answer["python"]
                .as_str()
                .map_or_else(|| python.to_string_lossy().into_owned(), String::from),
        ),
        message: (!available).then(|| UNAVAILABLE.into()),
    }
}

/// Whether faces can be restored, and what is missing if not.
pub fn face_status(app: &App) -> FaceRestoreStatus {
    let cache = app.state::<Cache>();
    let mut known = crate::jobs::lock(&cache.0);
    let exists = |status: &FaceRestoreStatus| {
        status
            .python_path
            .as_ref()
            .is_some_and(|p| Path::new(p).exists())
    };
    if let Some(status) = known.as_ref().filter(|status| exists(status)) {
        return status.clone();
    }
    let status = probe(app);
    *known = status.available.then(|| status.clone());
    status
}

/// Restore the faces of the picture file in place; `strength` from 0 to 100.
/// Never fails the job: what went wrong comes back as a warning, and the file is
/// then unchanged.
pub fn restore_face(
    app: &App,
    job: &Arc<JobContext>,
    image: &Path,
    strength: u32,
) -> Option<String> {
    if job.stopped() {
        return None;
    }
    let status = face_status(app);
    let python = match status.python_path {
        Some(python) if status.available => python,
        _ => return Some(status.message.unwrap_or_else(|| UNAVAILABLE.into())),
    };
    let extension = image
        .extension()
        .map_or_else(|| "png".into(), |e| e.to_string_lossy());
    let stem = image.file_stem().unwrap_or_default().to_string_lossy();
    let temporary = image.with_file_name(format!("{stem}.__facerestore__.{extension}"));
    let mut command = process::command(&python);
    command
        .arg(script(app))
        .arg("--input")
        .arg(image)
        .arg("--output")
        .arg(&temporary)
        .arg("--strength")
        .arg(format!("{:.2}", f64::from(strength.min(100)) / 100.0));
    let result = process::run(command, LIMIT, Some(job));
    let warning = match result {
        Ok(result) if result.status.success() && temporary.is_file() => {
            crate::output::rename(&temporary, image)
                .err()
                .map(|e| format!("Face restoration write failed: {e}"))
        }
        Ok(result) => {
            let text = result.stderr_text().trim().to_string();
            let text = if text.is_empty() {
                format!("exit code {}", result.status.code().unwrap_or(-1))
            } else {
                text
            };
            Some(format!("Face restoration skipped: {text}"))
        }
        Err(error) => Some(format!("Face restoration skipped: {error}")),
    };
    let _ = std::fs::remove_file(&temporary);
    warning.filter(|_| !job.stopped())
}
