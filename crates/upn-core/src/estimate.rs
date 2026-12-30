//! How long a job will take, said before it starts.
//!
//! From the measured times of earlier jobs with the same model on the same GPU.
//! Before there are any, from the speed that was measured when the GPU was
//! tuned, which is rougher. When nothing is known the answer is null.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::dispatch::{self, Handler};
use crate::jobs::{lock, JobKind};
use crate::models::{self, ModelSpec};
use crate::upscale::{Options, Size};
use crate::{channels, effort, family, gpu, App};

/// Seconds of one input megapixel for one model on one GPU.
const FILE: &str = "speeds.json";
const TUNING_FILE: &str = "tuning.json";
/// What one submission of a tuned GPU takes; upn-engine aims at this.
const SUBMISSION_SECONDS: f64 = 0.1;
/// Smaller pictures are mostly overhead and say little about the model.
const LEAST_PIXELS: u64 = 100_000;
/// How much a new measurement counts against what was known.
const NEW_SHARE: f64 = 0.4;
/// Writing a picture, per megapixel of the result.
const SAVE_SECONDS: f64 = 0.04;
/// Decoding and encoding next to the model in a video job.
const VIDEO_OVERHEAD: f64 = 1.15;

/// One writer at a time.
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn gpu_of(setting: &str) -> Option<String> {
    let index = *gpu::indices(setting).ok()?.first()?;
    let info = gpu::gpus().get(index)?;
    Some(format!("{}|{}", info.name, info.driver))
}

fn key(gpu: &str, model: &str, tta: bool) -> String {
    format!("{gpu}|{model}|{}", u8::from(tta))
}

fn load(data: &Path, file: &str) -> Map<String, Value> {
    std::fs::read(data.join(file))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Note how long the model took for this many input pixels. Called for real
/// jobs; failures to write are not worth telling.
pub(crate) fn record(data: &Path, model: &str, gpu: &str, tta: bool, pixels: u64, spent: Duration) {
    let Some(gpu) = gpu_of(gpu) else {
        return;
    };
    note(data, &key(&gpu, model, tta), pixels, spent);
}

/// The same for the frames of a video job, with the time of the whole job.
pub(crate) fn record_video(
    data: &Path,
    model: &str,
    gpu: &str,
    tta: bool,
    pixels: u64,
    spent: Duration,
) {
    let Some(gpu) = gpu_of(gpu) else {
        return;
    };
    note(data, &video_key(&key(&gpu, model, tta)), pixels, spent);
}

fn video_key(key: &str) -> String {
    format!("{key}|video")
}

fn note(data: &Path, key: &str, pixels: u64, spent: Duration) {
    if pixels < LEAST_PIXELS || spent.is_zero() {
        return;
    }
    let new = spent.as_secs_f64() / (pixels as f64 / 1e6);
    let _guard = lock(&FILE_LOCK);
    let mut all = load(data, FILE);
    let speed = match all.get(key).and_then(Value::as_f64) {
        Some(old) => old + (new - old) * NEW_SHARE,
        None => new,
    };
    all.insert(key.to_string(), speed.into());
    let _ = std::fs::create_dir_all(data)
        .and_then(|()| std::fs::write(data.join(FILE), Value::Object(all).to_string()));
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Request {
    kind: String,
    width: u32,
    height: u32,
    /// Frames of a video, or pictures.
    count: u64,
    model: String,
    /// The requested scale; only the size of the written files depends on it.
    scale: Value,
    double: bool,
    tta: bool,
    gpu_id: Option<String>,
    /// A folder whose pictures are counted instead of `width` x `height`.
    path: Option<PathBuf>,
    /// Only these files of the folder.
    files: Option<Vec<String>>,
    include_subfolders: bool,
}

#[derive(Debug, Serialize, PartialEq)]
struct Estimate {
    seconds: f64,
    /// From times of real jobs, not only from the tuning of the GPU.
    measured: bool,
}

/// The number of pictures of a folder and their pixels, from their headers.
fn folder_pixels(folder: &Path, files: Option<&[String]>, subfolders: bool) -> (u64, u64) {
    let paths: Vec<PathBuf> = match files {
        Some(files) if !files.is_empty() => files.iter().map(|f| folder.join(f)).collect(),
        _ => {
            let mut found = Vec::new();
            let mut folders = vec![folder.to_path_buf()];
            while let Some(folder) = folders.pop() {
                let Ok(entries) = std::fs::read_dir(folder) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        if subfolders {
                            folders.push(path);
                        }
                    } else {
                        found.push(path);
                    }
                }
            }
            found
        }
    };
    paths
        .iter()
        .filter_map(|path| image::image_dimensions(path).ok())
        .fold((0, 0), |(count, pixels), (w, h)| {
            (count + 1, pixels + u64::from(w) * u64::from(h))
        })
}

/// Seconds per input megapixel by the tuning of the GPU: its multiply-adds per
/// second against those of the model.
fn tuned(data: &Path, gpu: &str, model: &ModelSpec, tta: bool) -> Option<f64> {
    let per_submit = load(data, TUNING_FILE).get(gpu)?["macsPerSubmit"].as_f64()?;
    let turns = if tta { 8.0 } else { 1.0 };
    Some(model.work().ok()?.macs * 1e6 * turns * SUBMISSION_SECONDS / per_submit)
}

/// Seconds per input megapixel of "Auto" with all its models, and whether every
/// one of them was measured.
fn planned(
    app: &App,
    speeds: &Map<String, Value>,
    gpu: &str,
    plan: effort::Plan,
    scale: u32,
    tta: bool,
) -> Option<(f64, bool)> {
    let mut sum = (0.0, true);
    for id in plan.models() {
        let model = models::locate(id, None, &app.paths).ok()?;
        let known = speeds.get(&key(gpu, id, tta)).and_then(Value::as_f64);
        let speed = known.or_else(|| tuned(&app.paths.data, gpu, &model, tta))?;
        sum.0 += speed * f64::from(effort::reads(models::name_scale(id), scale));
        sum.1 &= known.is_some();
    }
    Some(sum)
}

fn estimate_with(app: &App, request: &Request, gpu: &str) -> Option<Estimate> {
    let (count, pixels) = match &request.path {
        Some(path) => folder_pixels(path, request.files.as_deref(), request.include_subfolders),
        None => {
            let one = u64::from(request.width) * u64::from(request.height);
            (request.count.max(1), one * request.count.max(1))
        }
    };
    if pixels == 0 {
        return None;
    }
    let custom = app.store.custom_models_path();
    let model = models::locate(&request.model, custom.as_deref(), &app.paths).ok()?;
    let speeds = load(&app.paths.data, FILE);
    let scale = match &request.scale {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    let scale = scale.map(|s| s.clamp(1, 16) as u32);
    let plan = effort::Plan::parse(&request.model);
    let native = match plan {
        Some(_) => 4,
        None => models::name_scale(model.ncnn_name()),
    };
    let scale = scale.unwrap_or(native);
    // "Auto" mixes models of one shape: the general one stands for it.
    let mut ids = vec![request.model.as_str()];
    if request.model == family::AUTO_ID {
        ids.push(family::CORE_ID);
    }
    let video = request.kind == "video";
    let find = |suffix: fn(&str) -> String| {
        ids.iter()
            .find_map(|id| speeds.get(&suffix(&key(gpu, id, request.tta)))?.as_f64())
    };
    // Times of video jobs have reading and writing in them already.
    let of_videos = video.then(|| find(video_key)).flatten();
    let known = of_videos.or_else(|| find(str::to_string));
    let (speed, measured) = if let Some(plan) = plan {
        let working = effort::working_scale(Size::Scale(scale), 1);
        planned(app, &speeds, gpu, plan, working, request.tta)?
    } else {
        let speed = known.or_else(|| tuned(&app.paths.data, gpu, &model, request.tta))?;
        (speed, known.is_some())
    };
    let overhead = if of_videos.is_some() {
        1.0
    } else {
        VIDEO_OVERHEAD
    };

    let mut megapixels = pixels as f64 / 1e6;
    let mut output = megapixels * f64::from(scale * scale);
    if request.double {
        // The second pass reads what the first made at the requested size.
        megapixels += output;
        output *= f64::from(scale * scale);
    }
    let seconds = if video {
        speed * megapixels * overhead
    } else {
        speed * megapixels + output * SAVE_SECONDS + count as f64 * 0.02
    };
    Some(Estimate { seconds, measured })
}

/// Open the GPU once while nothing else runs, which tunes it: a fraction of a
/// second on a small picture.
fn tune_when_idle(app: &Arc<App>, gpu_setting: &str) {
    let busy = [JobKind::Interactive, JobKind::Queue, JobKind::Preview]
        .iter()
        .any(|&kind| app.jobs.has_active(kind));
    if busy {
        return;
    }
    let Ok(model) = models::locate(family::CORE_ID, None, &app.paths) else {
        return;
    };
    let job = app.jobs.start(JobKind::Preview);
    let options = Options {
        gpu: gpu_setting.to_string(),
        ..Options::default()
    };
    if let Err(error) = app.upscalers.frames(&job, &model, &options, 64, 64) {
        app.log(&format!("The GPU could not be measured: {error}"));
    }
    app.jobs.finish(&job);
}

fn estimate(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let request: Request = dispatch::parse(payload)?;
    let setting = request.gpu_id.clone().unwrap_or_default();
    let Some(gpu) = gpu_of(&setting) else {
        return Ok(Value::Null);
    };
    if !load(&app.paths.data, TUNING_FILE).contains_key(&gpu) {
        tune_when_idle(app, &setting);
    }
    dispatch::answer(estimate_with(app, &request, &gpu))
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![(channels::ESTIMATE_TIME, Handler::Invoke(estimate))]
}

#[cfg(test)]
#[path = "estimate_tests.rs"]
mod tests;
