//! The commands of the page: checks, the events that the page reads, and the
//! rule that each command reports exactly one of done or error.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};
use serde_json::Value;

use super::compare::{for_model, Position, MAX_PATH_UNITS};
use super::meta::Metadata;
use super::read::{read, Picture};
use super::render::{execute, plan, render, report_saved, save_settings};
use super::write::save;
use super::{blend, face_status, names, run_batch, run_compare, trash_files};
use super::{BlendRule, Report, Run};
use crate::dispatch::{answer, parse, run_command, Handler, Outcome};
use crate::jobs::{lock, JobContext, JobKind};
use crate::output::{resolve_path, TempDir};
use crate::pixels::bleed_transparent_pixels;
use crate::types::{
    BatchUpscaylPayload, ImageFormat, ImageUpscaylPayload, ItemStatus, MultiModelDonePayload,
    MultiModelResult, MultiModelUpscaylPayload, PassInfo, RoiRect, RoiUpscaylDonePayload,
    RoiUpscaylPayload,
};
use crate::{channels, mix, App, Error, Pixels, Result};

const PATH_TOO_LONG: &str = "The filename exceeds the maximum path length allowed by Windows. \
     Please shorten the filename or choose a different save location.";
const PATH_LONG: &str = "The output filename exceeds 255 characters, which is over the max path \
     length allowed by Windows, though your OS supports it. Please consider shortening the \
     filename next time.";

fn request<T: serde::de::DeserializeOwned>(payload: Value) -> Result<T> {
    parse(payload).map_err(Error::Failed)
}

/// The progress text of the upscalers, which the page shows when it is shorter
/// than 10 characters.
fn percent(fraction: f64) -> String {
    format!("{:.2}%\n", fraction.clamp(0.0, 1.0) * 100.0)
}

/// The events that every command sends the same way.
fn common(app: &App, message: Report) {
    match message {
        Report::Warning(text) => app.emit(channels::UPSCAYL_WARNING, text),
        Report::MetadataError(text) => app.emit(channels::METADATA_ERROR, text),
        Report::Resizing => app.emit(channels::SCALING_AND_CONVERTING, Value::Null),
        _ => {}
    }
}

fn require_image(path: &str) -> Result<PathBuf> {
    let file = resolve_path(Path::new(path));
    if path.is_empty() || !file.is_file() {
        return Err(Error::Failed(format!(
            "The selected image path is not a valid file: {path}"
        )));
    }
    Ok(file)
}

fn require_output(path: &str) -> Result<()> {
    if path.trim().is_empty() || !Path::new(path).is_dir() {
        return Err(Error::Failed(format!(
            "The output path is not a valid folder: {path}"
        )));
    }
    Ok(())
}

fn single(app: &Arc<App>, out: &mut Outcome, settings: &ImageUpscaylPayload) -> Result<()> {
    require_image(&settings.image_path)?;
    require_output(&settings.output_path)?;
    let plan = plan(app, settings, false);
    let file = plan.out.file.clone();
    if file.to_string_lossy().encode_utf16().count() >= MAX_PATH_UNITS {
        if cfg!(windows) {
            return Err(Error::failed(PATH_TOO_LONG));
        }
        app.emit(channels::UPSCAYL_WARNING, PATH_LONG);
    }
    if plan.out.reuse {
        app.allow_file(&file);
        out.done(channels::UPSCAYL_DONE, file);
        return Ok(());
    }
    let job = out.start(JobKind::Interactive);
    let mut shown = String::new();
    let mut report = |message: Report| match message {
        Report::Progress(f) => {
            let text = percent(f.into());
            if text != shown {
                app.emit(channels::UPSCAYL_PROGRESS, &text);
                app.taskbar(Some(&job), Some(f.into()));
                shown = text;
            }
        }
        other => common(app, other),
    };
    execute(&mut Run::new(app, &job, &mut report), settings, plan)?;
    job.check()?;
    app.allow_file(&file);
    out.done(channels::UPSCAYL_DONE, file);
    app.notify("Upscayl", "Image upscayled successfully!");
    Ok(())
}

fn double(app: &Arc<App>, out: &mut Outcome, settings: &ImageUpscaylPayload) -> Result<()> {
    require_image(&settings.image_path)?;
    require_output(&settings.output_path)?;
    let plan = plan(app, settings, true);
    let file = plan.out.file.clone();
    let job = out.start(JobKind::Interactive);
    let mut pass = 1;
    let mut shown = String::new();
    let mut report = |message: Report| match message {
        Report::Pass { pass: next, total } => {
            pass = next;
            if pass > 1 {
                app.taskbar(Some(&job), Some(0.5));
            }
            app.emit(
                channels::UPSCAYL_PASS_INFO,
                PassInfo {
                    pass,
                    total_passes: total,
                },
            );
        }
        Report::Progress(f) => {
            let text = percent(f.into());
            if text != shown {
                app.emit(channels::DOUBLE_UPSCAYL_PROGRESS, &text);
                let overall = (f64::from(pass - 1) + f64::from(f)) / 2.0;
                app.taskbar(Some(&job), Some(overall));
                shown = text;
            }
        }
        other => common(app, other),
    };
    let done = execute(&mut Run::new(app, &job, &mut report), settings, plan);
    job.check()?;
    if let Err(error) = done {
        app.notify("Upscayl Failure", "Failed to upscale image!");
        return Err(Error::Failed(format!(
            "Error upscaling image. Error: {error}"
        )));
    }
    app.allow_file(&file);
    out.done(channels::DOUBLE_UPSCAYL_DONE, file);
    app.notify("Upscayled", "Image upscayled successfully!");
    Ok(())
}

fn folder(app: &Arc<App>, out: &mut Outcome, settings: &BatchUpscaylPayload) -> Result<()> {
    let job = out.start(JobKind::Interactive);
    let mut pass = 0;
    let mut shown = String::new();
    let mut report = |message: Report| match message {
        Report::Folder(info) => {
            app.taskbar(Some(&job), Some(info.fraction));
            let changed = std::mem::replace(&mut pass, info.pass) != info.pass;
            app.emit(channels::FOLDER_UPSCAYL_PROGRESS_INFO, info);
            if changed {
                app.emit(channels::FOLDER_UPSCAYL_PROGRESS, "0.00%");
            }
        }
        Report::Progress(f) => {
            let text = percent(f.into());
            if text != shown {
                app.emit(channels::FOLDER_UPSCAYL_PROGRESS, &text);
                shown = text;
            }
        }
        Report::Successful => app.emit(channels::FOLDER_UPSCAYL_PROGRESS, "Successful\n"),
        other => common(app, other),
    };
    let root = run_batch(&mut Run::new(app, &job, &mut report), settings)?;
    job.check()?;
    out.done(channels::FOLDER_UPSCAYL_DONE, root);
    app.notify("Upscayled", "Images upscayled successfully!");
    Ok(())
}

/// Progress of a comparison or a region preview.
fn model_events(app: &App, job: &JobContext, message: Report) {
    match message {
        Report::Model(info) => {
            if !job.stopped() {
                let overall = f64::from(info.overall_percent) / 100.0;
                app.emit(channels::MULTI_MODEL_UPSCAYL_PROGRESS, info);
                app.taskbar(Some(job), Some(overall));
            }
        }
        Report::Result(result) => app.emit(channels::MULTI_MODEL_UPSCAYL_RESULT, result),
        other => common(app, other),
    }
}

fn compare(app: &Arc<App>, out: &mut Outcome, settings: &MultiModelUpscaylPayload) -> Result<()> {
    let models = names::model_selection(&settings.models);
    if models.is_empty() {
        return Err(Error::failed(
            "Please select at least one model to compare.",
        ));
    }
    require_image(&settings.image.image_path)?;
    require_output(&settings.image.output_path)?;
    let job = out.start(JobKind::Interactive);
    let mut report = |message: Report| model_events(app, &job, message);
    let results = run_compare(&mut Run::new(app, &job, &mut report), settings)?;
    // From here on the command reports by itself, also when stopped.
    out.settle();
    app.jobs.finish(&job);
    // A newer run already owns the progress bar and the result view.
    if job.superseded() {
        return Ok(());
    }
    app.taskbar(Some(&job), None);
    let succeeded = results
        .iter()
        .filter(|r| r.status == ItemStatus::Done)
        .count();
    let first_error = results.first().and_then(|r| r.error.clone());
    let attempted = !results.is_empty();
    let stopped = job.stopped();
    app.emit(
        channels::MULTI_MODEL_UPSCAYL_DONE,
        MultiModelDonePayload { results, stopped },
    );
    if stopped {
    } else if succeeded > 0 {
        app.notify(
            "Upscayl-Next",
            &format!("Compared {succeeded}/{} models successfully!", models.len()),
        );
    } else if attempted {
        let text = first_error
            .unwrap_or_else(|| "All selected models failed during multi-model comparison.".into());
        app.emit(channels::UPSCAYL_ERROR, text);
    }
    Ok(())
}

/// Folder of the last preview. The page shows its files until the next one.
#[derive(Default)]
struct Preview(Mutex<Option<TempDir>>);

/// Cut the region out of the picture as it is displayed, so turned upright.
fn crop(picture: Picture, roi: RoiRect) -> Result<(Pixels, RoiRect, Option<Vec<u8>>)> {
    let Picture { pixels, meta } = picture;
    let buffer = RgbaImage::from_raw(pixels.width, pixels.height, pixels.rgba)
        .ok_or_else(|| Error::failed("Failed to crop ROI region: not a picture"))?;
    let mut image = DynamicImage::ImageRgba8(buffer);
    let turn = u8::try_from(meta.orientation).ok();
    if let Some(turn) = turn.and_then(Orientation::from_exif) {
        image.apply_orientation(turn);
    }
    let (x, y, width, height) =
        names::clamp_roi(roi, image.width(), image.height()).ok_or_else(|| {
            Error::failed(
                "Selected ROI region is too small (minimum 16×16 px). Draw a larger area.",
            )
        })?;
    let part = image.crop_imm(x, y, width, height).into_rgba8();
    let region = RoiRect {
        x: x.into(),
        y: y.into(),
        width: width.into(),
        height: height.into(),
    };
    Ok((
        Pixels::new(width, height, part.into_raw())?,
        region,
        meta.icc,
    ))
}

fn region(app: &Arc<App>, out: &mut Outcome, request: &RoiUpscaylPayload) -> Result<()> {
    let models = names::model_selection(&request.models);
    if models.is_empty() {
        return Err(Error::failed(
            "Please select at least one model for ROI preview.",
        ));
    }
    let image = require_image(&request.image.image_path)?;
    let job = out.start(JobKind::Interactive);
    let cropped = |error: Error| Error::Failed(format!("Failed to crop ROI region: {error}"));
    let whole = read(&image).map_err(cropped)?;
    // "Auto" judges the whole picture, as for its result.
    let recipes: Vec<_> = models
        .iter()
        .map(|id| mix::recipe(request.image.effort, id, &whole.pixels))
        .collect();
    let (mut pixels, roi, icc) = crop(whole, request.roi)?;

    let folder = app
        .temp
        .create(&app.paths.temp, "upscayl-roi-")
        .map_err(cropped)?;
    let folder_path = folder.path().to_path_buf();
    // Dropping the earlier folder removes it.
    let previous = lock(&app.state::<Preview>().0).replace(folder);
    drop(previous);

    let format = ImageFormat::parse(&request.image.save_image_as);
    if format.keeps_transparency() && pixels.has_alpha() {
        bleed_transparent_pixels(&mut pixels.rgba, pixels.width, pixels.height);
    }
    let meta = Metadata::profile(icc);
    let crop_path = folder_path.join("roi_crop.png");
    let mut plain = request.image.clone();
    plain.copy_metadata = false;
    plain.save_image_as = "png".into();
    plain.face_restore = false;
    save(
        app,
        &job,
        &pixels,
        &crop_path,
        &save_settings(&meta, &plain),
    )
    .map_err(cropped)?;
    app.allow_file(&crop_path);

    let passes = if request.double_upscale { 2 } else { 1 };
    let mut results = Vec::new();
    let mut report = |message: Report| model_events(app, &job, message);
    let mut run = Run::new(app, &job, &mut report);
    for (index, id) in models.iter().enumerate() {
        if job.stopped() {
            break;
        }
        let at = Position {
            index,
            models: models.len(),
            model: id,
            passes,
        };
        let mut one = request.image.clone();
        one.model = id.clone();
        one.copy_metadata = false;
        let target = folder_path.join(format!("roi_{index}_{id}.{}", format.extension()));
        let start = Instant::now();
        let done = for_model(&mut run, &at, |run| {
            let recipe = &recipes[index];
            // Smaller tiles are tried without a word here.
            let upscaled = render(run, &pixels, recipe, &one, request.double_upscale, &|_| {
                String::new()
            })?;
            let saved = save(
                run.app,
                run.job,
                &upscaled,
                &target,
                &save_settings(&meta, &one),
            )?;
            report_saved(run, saved, false);
            Ok(())
        });
        let mut result = MultiModelResult {
            model_id: id.clone(),
            duration_ms: start.elapsed().as_millis() as u64,
            ..MultiModelResult::default()
        };
        match done {
            Ok(()) => {
                at.report(run.report, passes, 1.0, index + 1);
                app.allow_file(&target);
                result.output_path = target.to_string_lossy().into_owned();
            }
            Err(_) if job.stopped() => break,
            Err(error) => {
                result.status = ItemStatus::Error;
                result.error = Some(error.to_string());
            }
        }
        results.push(result);
    }
    out.settle();
    app.jobs.finish(&job);
    if job.superseded() {
        return Ok(());
    }
    app.taskbar(Some(&job), None);
    app.emit(
        channels::ROI_UPSCAYL_DONE,
        RoiUpscaylDonePayload {
            crop_input_path: crop_path.to_string_lossy().into_owned(),
            roi,
            results,
            stopped: job.stopped(),
        },
    );
    Ok(())
}

fn upscayl(app: &Arc<App>, payload: Value) {
    run_command(app, |out| single(app, out, &request(payload)?));
}

fn double_upscayl(app: &Arc<App>, payload: Value) {
    run_command(app, |out| double(app, out, &request(payload)?));
}

fn folder_upscayl(app: &Arc<App>, payload: Value) {
    run_command(app, |out| folder(app, out, &request(payload)?));
}

fn multi_model_upscayl(app: &Arc<App>, payload: Value) {
    run_command(app, |out| compare(app, out, &request(payload)?));
}

fn roi_upscayl(app: &Arc<App>, payload: Value) {
    run_command(app, |out| region(app, out, &request(payload)?));
}

fn blend_images(app: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    let request = parse(payload)?;
    let done = blend(app, &request, BlendRule::App).map_err(|e| e.to_string())?;
    app.allow_file(Path::new(&done.result.output_path));
    answer(done.result)
}

fn trash(_: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    answer(trash_files(&parse(payload)?))
}

fn check_face_restore(app: &Arc<App>, _: Value) -> std::result::Result<Value, String> {
    answer(face_status(app))
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::UPSCAYL, Handler::Send(upscayl)),
        (channels::DOUBLE_UPSCAYL, Handler::Send(double_upscayl)),
        (channels::FOLDER_UPSCAYL, Handler::Send(folder_upscayl)),
        (
            channels::MULTI_MODEL_UPSCAYL,
            Handler::Send(multi_model_upscayl),
        ),
        (channels::ROI_UPSCAYL, Handler::Send(roi_upscayl)),
        (channels::BLEND_IMAGES, Handler::Invoke(blend_images)),
        (channels::MULTI_MODEL_TRASH_FILES, Handler::Invoke(trash)),
        (
            channels::CHECK_FACE_RESTORE,
            Handler::Invoke(check_face_restore),
        ),
    ]
}
