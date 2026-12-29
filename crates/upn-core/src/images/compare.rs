//! Several models on one picture, and putting rejected results in the recycle
//! bin.

use std::path::Path;
use std::time::Instant;

use super::names;
use super::read::{read, Picture};
use super::render::{render, report_saved, save_settings};
use super::write::save;
use super::{Report, Run};
use crate::output::{path_key, resolve_output, resolve_path, ResolveOptions};
use crate::types::{
    ItemStatus, MultiModelProgressInfo, MultiModelResult, MultiModelTrashPayload,
    MultiModelTrashResult, MultiModelUpscaylPayload, TrashFailure,
};
use crate::{mix, Error, Result};

/// Windows cannot open longer paths everywhere.
pub(crate) const MAX_PATH_UNITS: usize = 255;

const TOO_LONG: &str = "Output path exceeds the Windows 255-character limit. \
     Shorten the filename or choose a shorter output folder.";

/// Where one model of a comparison is, sent on as `Report::Model`.
pub(crate) struct Position<'a> {
    pub index: usize,
    pub models: usize,
    pub model: &'a str,
    pub passes: u32,
}

impl Position<'_> {
    pub fn report(
        &self,
        report: &mut dyn FnMut(Report),
        pass: u32,
        fraction: f64,
        completed: usize,
    ) {
        let own = names::overall(0, 1, pass, self.passes, fraction);
        let all = names::overall(self.index, self.models, pass, self.passes, fraction);
        report(Report::Model(MultiModelProgressInfo {
            model_index: self.index,
            total_models: self.models,
            model_id: self.model.to_string(),
            pass,
            total_passes: self.passes,
            model_percent: (own * 100.0).round() as u32,
            overall_percent: (all * 100.0).round() as u32,
            completed_models: completed,
        }));
    }
}

/// Run `work` with a `Run` whose progress is reported as that of one model.
pub(crate) fn for_model<T>(
    run: &mut Run,
    at: &Position,
    work: impl FnOnce(&mut Run) -> Result<T>,
) -> Result<T> {
    let report = &mut *run.report;
    let mut pass = 1;
    at.report(report, 1, 0.0, at.index);
    let mut translate = |message: Report| match message {
        Report::Pass { pass: next, .. } => {
            pass = next;
            at.report(report, pass, 0.0, at.index);
        }
        Report::Progress(f) => at.report(report, pass, f64::from(f), at.index),
        Report::Resizing => {}
        other => report(other),
    };
    let mut inner = Run {
        strict_faces: run.strict_faces,
        app: run.app,
        job: run.job,
        models_dir: run.models_dir.clone(),
        report: &mut translate,
    };
    work(&mut inner)
}

/// Upscale one picture with each of the models. A model that fails gives a
/// result with an error. A stopped job returns the results it has.
pub fn run_compare(
    run: &mut Run,
    settings: &MultiModelUpscaylPayload,
) -> Result<Vec<MultiModelResult>> {
    let models = names::model_selection(&settings.models);
    if models.is_empty() {
        return Err(Error::failed(
            "Please select at least one model to compare.",
        ));
    }
    let image = resolve_path(Path::new(&settings.image.image_path));
    let folder = resolve_path(Path::new(&settings.image.output_path));
    let Picture { pixels, meta } = read(&image)?;
    let passes = if settings.double_upscale { 2 } else { 1 };
    let mut results = Vec::new();
    for (index, id) in models.iter().enumerate() {
        if run.job.stopped() {
            break;
        }
        let mut one = settings.image.clone();
        one.model = id.clone();
        let base = folder.join(names::result_name(
            &image,
            id,
            &one,
            settings.double_upscale,
        ));
        let out = resolve_output(
            &run.app.paths.data,
            &base,
            &[&image],
            one.overwrite,
            ResolveOptions::default(),
        );
        let at = Position {
            index,
            models: models.len(),
            model: id,
            passes,
        };
        let mut result = MultiModelResult {
            model_id: id.clone(),
            output_path: out.file.to_string_lossy().into_owned(),
            ..MultiModelResult::default()
        };
        let length = result.output_path.encode_utf16().count();
        if cfg!(windows) && length >= MAX_PATH_UNITS {
            result.output_path.clear();
            result.status = ItemStatus::Error;
            result.error = Some(TOO_LONG.into());
        } else if out.reuse {
            result.cached = true;
            at.report(run.report, passes, 1.0, index + 1);
        } else {
            let start = Instant::now();
            let done = for_model(run, &at, |run| {
                let recipe = mix::recipe(one.effort, id, &pixels);
                let upscaled = render(
                    run,
                    &pixels,
                    &recipe,
                    &one,
                    settings.double_upscale,
                    &|tile| {
                        format!(
                            "The GPU ran out of memory on \"{id}\". \
                             Retrying with a smaller tile size ({tile}px)..."
                        )
                    },
                )?;
                let saved = save(
                    run.app,
                    run.job,
                    &upscaled,
                    &out.file,
                    &save_settings(&meta, &one),
                )?;
                report_saved(run, saved, one.copy_metadata);
                Ok(())
            });
            result.duration_ms = start.elapsed().as_millis() as u64;
            match done {
                Ok(()) => {
                    at.report(run.report, passes, 1.0, index + 1);
                    if let Err(error) = out.record() {
                        run.app
                            .log(&format!("Could not record the result: {error}"));
                    }
                }
                Err(_) if run.job.stopped() => break,
                Err(error) => {
                    run.app.log(&format!("❌ Model {id} failed: {error}"));
                    result.output_path.clear();
                    result.status = ItemStatus::Error;
                    result.error = Some(error.to_string());
                }
            }
        }
        if result.status == ItemStatus::Done {
            run.app.allow_file(Path::new(&result.output_path));
        }
        (run.report)(Report::Result(&result));
        results.push(result);
    }
    Ok(results)
}

/// Put files into the recycle bin. `recycle` must never delete for good.
fn discard(
    request: &MultiModelTrashPayload,
    recycle: &dyn Fn(&Path) -> std::result::Result<(), String>,
) -> MultiModelTrashResult {
    let protected: Vec<String> = request
        .protected_paths
        .iter()
        .map(|p| path_key(Path::new(p)))
        .collect();
    let mut result = MultiModelTrashResult::default();
    for path in &request.file_paths {
        let file = resolve_path(Path::new(path));
        let done = if protected.contains(&path_key(&file)) {
            Err("Protected source file cannot be discarded.".to_string())
        } else {
            match std::fs::symlink_metadata(&file) {
                // Already gone is what was wanted.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
                Ok(meta) if !meta.is_file() => Err("Only files can be discarded.".into()),
                Ok(_) => recycle(&file),
            }
        };
        match done {
            Ok(()) => result.trashed.push(path.clone()),
            Err(error) => result.failed.push(TrashFailure {
                path: path.clone(),
                error,
            }),
        }
    }
    result
}

/// The `trash` crate leaves a file where it is, with an error, when it cannot be
/// recycled (no recycle bin on the drive, too large).
fn recycle(file: &Path) -> std::result::Result<(), String> {
    trash::delete(file).map_err(|error| error.to_string())
}

/// Move rejected results to the recycle bin; sources are protected.
pub fn trash_files(request: &MultiModelTrashPayload) -> MultiModelTrashResult {
    discard(request, &recycle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    /// "discarding never deletes for good" of version 2.
    #[test]
    fn sources_folders_and_failures_are_not_discarded() {
        let folder = TempFolder::new("discard");
        let source = folder.path().join("source.png");
        let other = folder.path().join("other.png");
        std::fs::write(&source, "s").unwrap();
        std::fs::write(&other, "o").unwrap();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let request = MultiModelTrashPayload {
            file_paths: vec![
                text(&source),
                text(&other),
                text(folder.path()),
                text(&folder.path().join("gone.png")),
            ],
            protected_paths: vec![text(&source)],
        };
        let result = discard(&request, &|_| Err("no bin".into()));
        assert_eq!(result.trashed, [text(&folder.path().join("gone.png"))]);
        let errors: Vec<&str> = result.failed.iter().map(|f| f.error.as_str()).collect();
        assert_eq!(
            errors,
            [
                "Protected source file cannot be discarded.",
                "no bin",
                "Only files can be discarded."
            ]
        );
        assert!(source.exists() && other.exists());
    }
}
