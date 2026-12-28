//! The channels of the video tab.

use std::sync::Arc;

use serde_json::Value;

use crate::channels;
use crate::dispatch::{answer, parse, run_command, Handler};
use crate::jobs::{JobContext, JobKind};
use crate::types::ItemStatus;
use crate::types::{
    BatchVideoDonePayload, BatchVideoItemResult, BatchVideoProgressInfo, BatchVideoUpscaylPayload,
    VideoDoneInfo, VideoProgressInfo, VideoUpscaylPayload,
};
use crate::{App, Error, Result};

use super::run::{self, Hooks};
use super::{ffmpeg, install, probe, session};

/// A video or an animated GIF.
pub(super) fn one(
    app: &Arc<App>,
    job: &Arc<JobContext>,
    payload: &VideoUpscaylPayload,
    hooks: &mut Hooks,
) -> Result<VideoDoneInfo> {
    run::run(app, job, payload, hooks)
}

/// Progress of a command: the two events and the taskbar, nothing once stopped.
fn show(app: &App, job: &JobContext, info: &VideoProgressInfo) {
    if job.stopped() {
        return;
    }
    app.emit(channels::UPSCAYL_VIDEO_PROGRESS_INFO, info);
    app.emit(channels::UPSCAYL_VIDEO_PROGRESS, &info.message);
    app.taskbar(Some(job), Some(info.percent / 100.0));
}

fn warn(app: &App, job: &JobContext, text: &str) {
    if !job.stopped() {
        app.log(text);
        app.emit(channels::UPSCAYL_WARNING, text);
    }
}

fn start(app: &Arc<App>, payload: impl FnOnce() -> Result<VideoUpscaylPayload>) {
    run_command(app, |out| {
        let payload = payload()?;
        let job = out.start(JobKind::Interactive);
        let mut progress = |info: &VideoProgressInfo| show(app, &job, info);
        let mut warning = |text: &str| warn(app, &job, text);
        let mut hooks = Hooks {
            progress: &mut progress,
            warning: &mut warning,
            segments: true,
        };
        let done = one(app, &job, &payload, &mut hooks);
        job.check()?;
        let done = done?;
        app.allow_file(std::path::Path::new(&done.output_path));
        out.done(channels::UPSCAYL_VIDEO_DONE, done);
        app.notify("Upscayl-Next", "Video upscaled successfully!");
        Ok(())
    });
}

fn upscale(app: &Arc<App>, payload: Value) {
    start(app, || parse(payload).map_err(Error::Failed));
}

fn resume(app: &Arc<App>, payload: Value) {
    let id = payload.as_str().unwrap_or_default().to_string();
    start(app, || {
        if session::load(app, &id).is_none() {
            return Err(Error::Failed(format!("Video session not found: {id}")));
        }
        Ok(VideoUpscaylPayload {
            resume_session_id: Some(id.clone()),
            ..Default::default()
        })
    });
}

fn batch(app: &Arc<App>, payload: Value) {
    run_command(app, |out| {
        let request: BatchVideoUpscaylPayload = parse(payload).map_err(Error::Failed)?;
        let mut paths: Vec<String> = Vec::new();
        for path in request.video_paths.iter().map(|p| p.trim()) {
            if !path.is_empty() && !paths.iter().any(|p| p == path) {
                paths.push(path.to_string());
            }
        }
        if paths.is_empty() {
            return Err(Error::failed(
                "Please add at least one video to the batch queue.",
            ));
        }
        let job = out.start(JobKind::Interactive);
        let total = paths.len();
        let mut results = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            if job.stopped() {
                break;
            }
            let payload = VideoUpscaylPayload {
                video_path: path.clone(),
                trim_start_seconds: None,
                trim_end_seconds: None,
                resume_session_id: None,
                ..request.video.clone()
            };
            let completed = results.len();
            let mut progress = |info: &VideoProgressInfo| {
                if job.stopped() {
                    return;
                }
                app.emit(
                    channels::BATCH_VIDEO_PROGRESS,
                    BatchVideoProgressInfo {
                        video_index: index + 1,
                        total_videos: total,
                        current_video_path: path.clone(),
                        completed_videos: completed,
                        video_progress: Some(info.clone()),
                    },
                );
                let mut overall = info.clone();
                overall.percent =
                    ((index as f64 + info.percent / 100.0) / total as f64 * 100.0).round();
                overall.message = format!("[{}/{total}] {}", index + 1, info.message);
                show(app, &job, &overall);
            };
            let mut warning = |text: &str| warn(app, &job, text);
            let mut hooks = Hooks {
                progress: &mut progress,
                warning: &mut warning,
                segments: true,
            };
            let done = one(app, &job, &payload, &mut hooks);
            if job.stopped() {
                break;
            }
            let result = match done {
                Ok(done) => {
                    app.allow_file(std::path::Path::new(&done.output_path));
                    BatchVideoItemResult {
                        video_path: path.clone(),
                        status: ItemStatus::Done,
                        done_info: Some(done),
                        error: None,
                    }
                }
                Err(Error::Stopped) => break,
                Err(error) => {
                    app.log(&format!("{path}: {error}"));
                    BatchVideoItemResult {
                        video_path: path.clone(),
                        status: ItemStatus::Error,
                        done_info: None,
                        error: Some(error.to_string()),
                    }
                }
            };
            results.push(result);
        }
        out.settle();
        let stopped = job.stopped();
        let succeeded = results.iter().filter(|r| r.done_info.is_some()).count();
        if !job.superseded() {
            app.emit(
                channels::BATCH_VIDEO_DONE,
                BatchVideoDonePayload { results, stopped },
            );
            if !stopped {
                app.notify(
                    "Upscayl-Next",
                    &format!("Batch video upscaling finished ({succeeded}/{total} succeeded)."),
                );
            }
        }
        Ok(())
    });
}

fn check(app: &Arc<App>, _: Value) -> std::result::Result<Value, String> {
    answer(ffmpeg::status(app))
}

fn install_ffmpeg(app: &Arc<App>, _: Value) -> std::result::Result<Value, String> {
    answer(install::install(app)?)
}

fn cancel_install(app: &Arc<App>, _: Value) {
    install::cancel(app);
}

fn info(app: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    let path = payload.as_str().filter(|p| !p.is_empty());
    let found = path.and_then(|path| {
        let ffprobe = ffmpeg::find(app, "ffprobe")?;
        probe::probe(&ffprobe, std::path::Path::new(path), None).map(|media| media.info)
    });
    if let Some(info) = &found {
        app.allow_file(std::path::Path::new(&info.path));
    }
    answer(found)
}

fn sessions(app: &Arc<App>, _: Value) -> std::result::Result<Value, String> {
    answer(session::list(app))
}

fn discard(app: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    answer(session::discard(app, payload.as_str().unwrap_or_default()))
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::CHECK_FFMPEG, Handler::Invoke(check)),
        (channels::INSTALL_FFMPEG, Handler::Invoke(install_ffmpeg)),
        (
            channels::CANCEL_INSTALL_FFMPEG,
            Handler::Now(cancel_install),
        ),
        (channels::GET_VIDEO_INFO, Handler::Invoke(info)),
        (channels::UPSCAYL_VIDEO, Handler::Send(upscale)),
        (channels::RESUME_VIDEO_SESSION, Handler::Send(resume)),
        (channels::BATCH_VIDEO_UPSCAYL, Handler::Send(batch)),
        (channels::LIST_VIDEO_SESSIONS, Handler::Invoke(sessions)),
        (channels::DISCARD_VIDEO_SESSION, Handler::Invoke(discard)),
    ]
}
