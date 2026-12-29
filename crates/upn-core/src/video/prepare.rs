//! The parts of a job around the frames: its settings as they are saved, the
//! identity of model and source, the streams of the original and the finished
//! file.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::effort::{Effort, VideoPlan};
use crate::family::{self, Members};
use crate::jobs::{lock, JobContext};
use crate::mix::RESTORE_VERSION;
use crate::models::ModelSpec;
use crate::output::{self, mtime_ms, unique_path};
use crate::types::{VideoSessionManifest, VideoUpscaylPayload};
use crate::{process, App, Error, Result};

use super::args::{self, Profile, StreamInput};
use super::ffmpeg;
use super::probe::Media;
use super::session;
use super::streams;
use super::work::{exit_text, Ledger, Plan};

/// The settings of a fresh job, in the form in which they are saved.
pub(super) fn manifest_of(payload: &VideoUpscaylPayload) -> VideoSessionManifest {
    let custom = payload.custom_width.filter(|_| payload.use_custom_width);
    let factor = match payload.frame_interpolation {
        2 | 4 => payload.frame_interpolation,
        _ => 1,
    };
    let normal = |text: &str| {
        let path: PathBuf = Path::new(text).components().collect();
        path.to_string_lossy().into_owned()
    };
    VideoSessionManifest {
        input_video: normal(&payload.video_path),
        output_base_path: normal(&payload.output_path),
        model: payload.model.clone(),
        scale: payload.scale.to_string(),
        use_custom_width: custom.is_some(),
        custom_width: custom.map(|w| w.to_string()).unwrap_or_default(),
        gpu_id: payload.gpu_id.clone(),
        tile_size: payload.tile_size,
        tta_mode: payload.tta_mode,
        threads: payload.threads.clone(),
        video_codec: payload.video_codec.clone(),
        video_container: payload.video_container.clone(),
        video_quality: payload.video_quality.clone(),
        keep_audio: payload.keep_audio,
        intermediate_format: if payload.intermediate_format == "png" {
            "png".into()
        } else {
            "jpg".into()
        },
        use_hardware_encoding: payload.use_hardware_encoding,
        deduplicate_frames: payload.deduplicate_frames,
        frame_interpolation: factor,
        interpolation_engine: payload.interpolation_engine.clone(),
        trim_start_seconds: payload.trim_start_seconds,
        trim_end_seconds: payload.trim_end_seconds,
        color_pipeline: Some(1),
        differential: Some(payload.differential.clone()),
        // Medium is what a session without it is.
        effort: (payload.effort != Effort::Medium).then(|| payload.effort.id().to_string()),
        ..Default::default()
    }
}

/// The request that starts a session of version 2 again.
pub(super) fn payload_of(manifest: &VideoSessionManifest) -> VideoUpscaylPayload {
    let custom = manifest.custom_width.parse().ok().filter(|&w: &u32| w > 0);
    VideoUpscaylPayload {
        video_path: manifest.input_video.clone(),
        output_path: manifest.output_base_path.clone(),
        model: manifest.model.clone(),
        scale: manifest
            .scale
            .parse()
            .ok()
            .filter(|&s: &u32| s > 0)
            .unwrap_or(4),
        use_custom_width: manifest.use_custom_width,
        custom_width: custom,
        gpu_id: manifest.gpu_id.clone(),
        tile_size: manifest.tile_size,
        tta_mode: manifest.tta_mode,
        threads: manifest.threads.clone(),
        video_codec: manifest.video_codec.clone(),
        video_container: manifest.video_container.clone(),
        video_quality: manifest.video_quality.clone(),
        keep_audio: manifest.keep_audio,
        intermediate_format: manifest.intermediate_format.clone(),
        use_hardware_encoding: manifest.use_hardware_encoding,
        deduplicate_frames: manifest.deduplicate_frames,
        frame_interpolation: manifest.frame_interpolation,
        interpolation_engine: manifest.interpolation_engine.clone(),
        trim_start_seconds: manifest.trim_start_seconds,
        trim_end_seconds: manifest.trim_end_seconds,
        resumable: true,
        effort: effort_of(manifest),
        differential: manifest
            .differential
            .clone()
            .unwrap_or_else(|| "exact".into()),
        ..Default::default()
    }
}

/// The effort that a session was started with.
pub(super) fn effort_of(manifest: &VideoSessionManifest) -> Effort {
    let saved = manifest.effort.as_deref().and_then(Effort::parse);
    saved.unwrap_or_default()
}

/// Identifies the files of a model, so that a session is not finished with
/// another one. `level` is set when the effort changes what the frames are made
/// of, with the second model when it takes part.
pub(super) fn model_hash(
    model: &ModelSpec,
    members: Option<&Members>,
    level: Option<(Effort, VideoPlan, Option<&ModelSpec>)>,
) -> String {
    let mut hash = Sha256::new();
    let files = |model: &ModelSpec| {
        let name = model.ncnn_name();
        [
            format!("{name}.param"),
            format!("{name}.bin"),
            model.id.clone(),
        ]
        .map(|file| model.dir.join(file))
    };
    let mut all = files(model).to_vec();
    all.extend(members.map(family::files).unwrap_or_default());
    if let Some((effort, plan, second)) = level {
        let restore = if plan.restore { RESTORE_VERSION } else { 0 };
        let text = format!("{} {} {} {restore}", effort.id(), plan.anime, plan.mirror);
        hash.update(text.as_bytes());
        all.extend(second.into_iter().flat_map(files));
    }
    for file in all {
        let Ok(mut file) = std::fs::File::open(file) else {
            continue;
        };
        let mut block = vec![0; 1 << 20];
        while let Ok(count @ 1..) = file.read(&mut block) {
            hash.update(&block[..count]);
        }
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn source_stamp(file: &Path) -> Option<(u64, f64)> {
    let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    Some((meta.len(), mtime_ms(meta.modified().ok()?)))
}

pub(super) fn works(app: &App, name: &str, missing: &str) -> Result<PathBuf> {
    ffmpeg::find(app, name)
        .filter(|path| ffmpeg::version(path, 5).is_some())
        .ok_or_else(|| Error::failed(missing))
}

/// The arguments for audio, subtitles and chapters that work for this file,
/// tried on its first seconds so that a finished upscale is not wasted on them.
/// None means: only the audio, converted.
#[allow(clippy::too_many_arguments)]
pub(super) fn stream_args(
    job: &JobContext,
    ffmpeg: &Path,
    input: &Path,
    media: &Media,
    profile: &Profile,
    keep_audio: bool,
    starts_later: bool,
    work: &Path,
) -> Result<Option<Vec<String>>> {
    let Some(source) = &media.info.source_streams else {
        return Ok(None);
    };
    let mut without_fonts = source.clone();
    without_fonts.attachments = 0;
    let mut without_subtitles = without_fonts.clone();
    without_subtitles.subtitles.clear();
    let trial = work.join(format!("streams.{}", profile.container));
    for source in [source, &without_fonts, &without_subtitles] {
        let mut request = streams::Request {
            source,
            container: profile.container,
            keep_audio,
            starts_later,
            audio: profile.audio(),
            input: 0,
        };
        let tried = streams::build(&request);
        let fits = !tried.iter().any(|a| a == "-map") || {
            let mut command = process::command(ffmpeg);
            command.args(["-y", "-nostdin", "-loglevel", "error", "-t", "5", "-i"]);
            command.arg(input).args(&tried).arg(&trial);
            let run = process::run(command, Duration::from_secs(300), Some(job));
            let _ = std::fs::remove_file(&trial);
            match run {
                Ok(run) => run.status.success(),
                Err(Error::Stopped) => return Err(Error::Stopped),
                Err(_) => false,
            }
        };
        if fits {
            request.input = 1;
            return Ok(Some(streams::build(&request)));
        }
    }
    Ok(None)
}

/// Removes the session folder of a run that never got as far as its manifest.
pub(super) struct Unsaved(pub Option<PathBuf>);

impl Drop for Unsaved {
    fn drop(&mut self) {
        if let Some(folder) = &self.0 {
            session::remove_folder(folder);
        }
    }
}

/// Give the finished file its name; never replaces one.
pub(super) fn publish(partial: &Path, mut target: PathBuf) -> Result<PathBuf> {
    if !std::fs::metadata(partial).is_ok_and(|m| m.len() > 0) {
        return Err(Error::failed(
            "FFmpeg completed, but the output video file was missing or empty.",
        ));
    }
    if target.exists() {
        let folder = target.parent().unwrap_or(Path::new("."));
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        target = unique_path(folder, &name);
    }
    output::rename(partial, &target)?;
    Ok(target)
}

/// Join the segments and add the streams of the original.
pub(super) fn join(
    job: &JobContext,
    ledger: &Ledger,
    plan: &Plan,
    folder: &Path,
    streams: Option<&StreamInput>,
    partial: &Path,
) -> Result<()> {
    let chunks = lock(&ledger.manifest).completed_chunks.clone();
    let list: String = chunks
        .iter()
        .map(|&index| args::concat_line(&plan.segment(index)))
        .collect();
    let file = folder.join("concat.txt");
    std::fs::write(&file, list)?;
    let mut command = process::command(&plan.ffmpeg);
    command.args(args::concat(&file, streams, &plan.profile, partial).0);
    let run = process::run(command, Duration::from_secs(24 * 3600), Some(job))?;
    if !run.status.success() {
        return Err(Error::Failed(exit_text(
            "FFmpeg failed while finalizing the upscaled video",
            run.status.code(),
            &run.stderr_text(),
        )));
    }
    Ok(())
}
