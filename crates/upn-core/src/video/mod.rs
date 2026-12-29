//! Video and GIF jobs, FFmpeg and sessions.
//!
//! # For the queue and the command line
//!
//! [`upscale_video`] runs one video or animated GIF without the page: no
//! events, no taskbar, no notification. The caller starts and finishes the job.
//! `Ok(None)` means that the job was stopped. A resumable job (payload
//! `resumable`) keeps its session then, and after an error.
//!
//! # How it works
//!
//! `run` plans a job, `work` turns source frames into segments: decoder FFmpeg,
//! engine and encoder FFmpeg at once (`pipe`), or picture files for RIFE and for
//! models that only the external programs run (`files`). `session` keeps what a
//! stopped job needs to go on.

mod args;
mod commands;
mod direct;
mod ffmpeg;
mod files;
mod install;
mod mixer;
mod pipe;
mod prepare;
mod probe;
mod report;
mod run;
mod session;
mod streams;
mod work;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::dispatch::Handler;
use crate::effort;
use crate::jobs::JobContext;
use crate::types::{VideoDoneInfo, VideoProgressInfo, VideoUpscaylPayload};
use crate::{App, Error, Result};

/// For reading the first frames of a video (`content`).
pub(crate) use ffmpeg::find as find_ffmpeg;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    commands::handlers()
}

/// The one lookup of FFmpeg and FFprobe, also for animated GIFs.
pub(crate) use ffmpeg::find as find_tool;

/// Whether FFmpeg and FFprobe are there.
pub fn has_ffmpeg(app: &App) -> bool {
    ["ffmpeg", "ffprobe"]
        .iter()
        .all(|name| ffmpeg::find(app, name).is_some())
}

/// The result file of `payload` as long as no file of that name exists, so that
/// the command line can skip or replace it. `Ok(None)` when FFprobe finds no
/// video in the input.
pub fn expected_output(app: &App, payload: &VideoUpscaylPayload) -> Result<Option<PathBuf>> {
    let input = crate::output::resolve_path(Path::new(&payload.video_path));
    let Some(media) =
        ffmpeg::find(app, "ffprobe").and_then(|ffprobe| probe::probe(&ffprobe, &input, None))
    else {
        return Ok(None);
    };
    let (start, end) = (payload.trim_start_seconds, payload.trim_end_seconds);
    let duration = media.info.duration;
    if args::is_empty_range(start, end, duration) {
        return Err(Error::failed(
            "the time range is empty. --start must be before --end and within the video.",
        ));
    }
    let size = match payload.custom_width {
        Some(width) if payload.use_custom_width => format!("{width}px"),
        _ => format!("{}x", payload.scale),
    };
    let gif = input
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let name = if gif && payload.keep_gif {
        let stem = input.file_stem().unwrap_or_default().to_string_lossy();
        format!(
            "{stem}_upscayl_{}_{size}.gif",
            run::gif_payload(payload).model
        )
    } else {
        let profile = args::profile(
            &payload.video_codec,
            &payload.video_container,
            &payload.video_quality,
        );
        args::output_name(
            &input,
            &effort::name_of(payload.effort, &payload.model),
            &size,
            payload.frame_interpolation.max(1),
            args::trim_range(start, end, duration),
            profile.container,
        )
    };
    let folder = crate::output::resolve_path(Path::new(&payload.output_path));
    Ok(Some(folder.join(name)))
}

/// Upscale one video. `progress` gets the state as the page shows it, `warning`
/// the texts of `UPSCAYL_WARNING`.
pub fn upscale_video(
    app: &Arc<App>,
    job: &Arc<JobContext>,
    payload: &VideoUpscaylPayload,
    progress: &mut dyn FnMut(&VideoProgressInfo),
    warning: &mut dyn FnMut(&str),
) -> Result<Option<VideoDoneInfo>> {
    let mut hooks = run::Hooks {
        progress,
        warning,
        segments: false,
    };
    match commands::one(app, job, payload, &mut hooks) {
        Ok(done) => Ok(Some(done)),
        Err(Error::Stopped) => Ok(None),
        // A stop kills FFmpeg, which can show up as any error.
        Err(_) if job.stopped() => Ok(None),
        Err(error) => Err(error),
    }
}
