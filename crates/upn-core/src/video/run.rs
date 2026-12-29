//! One video job from its request to the published file.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::effort::{self, Effort, VideoPlan, WHOLE};
use crate::family;
use crate::jobs::{lock, JobContext};
use crate::models;
use crate::output::{resolve_path, unique_path};
use crate::types::{ModelsUsed, TimeRange, VideoDoneInfo, VideoUpscaylPayload};
use crate::upscale::{Options, Size};
use crate::{App, Error, Result};

use super::args::{self, Decode, StreamInput};
use super::direct::Differential;
use super::ffmpeg::{self, Capabilities};
use super::files::FilesModel;
use super::mixer::Mixed;
use super::pipe::{Decoded, Kills};
use super::prepare::{
    effort_of, join, manifest_of, model_hash, payload_of, publish, source_stamp, stream_args,
    works, Unsaved,
};
use super::probe;
use super::report::{Report, Stage};
use super::session;
use super::streams;
use super::work::{self, Ledger, Plan, Work};

/// Source frames per segment of a resumable job.
pub const SEGMENT: u64 = 150;

/// What the caller wants to hear.
pub struct Hooks<'a> {
    pub progress: &'a mut dyn FnMut(&crate::types::VideoProgressInfo),
    pub warning: &'a mut dyn FnMut(&str),
    /// Emit `VIDEO_SEGMENT`.
    pub segments: bool,
}

const NO_FFMPEG: &str = "FFmpeg was not found. Install FFmpeg and make sure it is available \
     in your PATH to upscale videos.";
const NO_FFPROBE: &str = "FFprobe was not found. Install FFmpeg (including ffprobe) and make \
     sure it is available in your PATH to upscale videos.";

/// What a GIF is made with: its frames are not mixed, so "Auto" is the general
/// model, and the result is named after that.
pub(super) fn gif_payload(payload: &VideoUpscaylPayload) -> VideoUpscaylPayload {
    let mut payload = payload.clone();
    if payload.model == family::AUTO_ID {
        payload.model = family::CORE_ID.to_string();
    }
    payload.effort = Effort::Medium;
    payload
}

/// Run a video job. `Err(Stopped)` when it was stopped.
pub fn run(
    app: &Arc<App>,
    job: &Arc<JobContext>,
    payload: &VideoUpscaylPayload,
    hooks: &mut Hooks,
) -> Result<VideoDoneInfo> {
    let started = Instant::now();
    session::remove_orphans_once(app);
    let gif = Path::new(&payload.video_path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    if gif && payload.keep_gif && payload.resume_session_id.is_none() {
        let used = gif_payload(payload);
        let done = crate::images::run_gif(app, job, &used, hooks.progress, hooks.warning)?;
        let mut done = done.ok_or(Error::Stopped)?;
        if payload.model == family::AUTO_ID {
            done.models_used = Some(ModelsUsed {
                real: 0.0,
                anime: 0.0,
                core: 1.0,
            });
        }
        return Ok(done);
    }
    let mut payload = payload.clone();
    let mut resumed = None;
    let mut _held = None;
    // A session of version 2 that is started again, removed once that worked.
    let mut replaced = None;
    if let Some(id) = payload.resume_session_id.take() {
        let guard = session::hold(app, &id, Some(job))?;
        job.check()?;
        let manifest = session::load(app, &id).ok_or_else(|| {
            Error::Failed(format!("Could not find resumable video session: {id}"))
        })?;
        if manifest.legacy {
            payload = payload_of(&manifest);
            replaced = Some(id);
        } else {
            _held = Some(guard);
            resumed = Some(manifest);
        }
    }
    let resume = resumed.is_some();
    let ffmpeg = works(app, "ffmpeg", NO_FFMPEG)?;
    let ffprobe = works(app, "ffprobe", NO_FFPROBE)?;
    let mut manifest = resumed.unwrap_or_else(|| manifest_of(&payload));
    let resumable = resume || payload.resumable;

    let input = resolve_path(Path::new(&manifest.input_video));
    let stamp = source_stamp(&input).ok_or_else(|| {
        Error::Failed(format!(
            "The video file does not exist or cannot be read: {}",
            manifest.input_video
        ))
    })?;
    // The page plays the source next to the result. A resumed or queued job
    // may have a file that nobody picked since the app started.
    app.allow_file(&input);
    let out_dir = resolve_path(Path::new(&manifest.output_base_path));
    if manifest.output_base_path.is_empty() || !out_dir.is_dir() {
        return Err(Error::Failed(format!(
            "The output folder does not exist or cannot be read: {}",
            manifest.output_base_path
        )));
    }
    let changed = manifest.source_size.is_some_and(|size| size != stamp.0)
        || manifest
            .source_mtime_ms
            .is_some_and(|time| (time - stamp.1).abs() > 1.0);
    if resume && changed {
        return Err(Error::failed(
            "The source video was changed or replaced since this session was started, so it \
             cannot be resumed. Discard the session and start the video again.",
        ));
    }
    let media = probe::probe(&ffprobe, &input, Some(job));
    job.check()?;
    let mut media = media.ok_or_else(|| {
        Error::failed(
            "Could not read video metadata with FFprobe. Please check that the file is a \
             valid, uncorrupted video.",
        )
    })?;
    if resume {
        // Frame numbers have to mean the same as before.
        media.info.fps = manifest.fps;
        media.info.fps_rational = manifest.fps_rational.clone();
        media.info.duration = manifest.duration;
        media.info.has_audio = manifest.has_audio;
    }
    let info = &media.info;
    let (start, end) = (manifest.trim_start_seconds, manifest.trim_end_seconds);
    if !resume && args::is_empty_range(start, end, info.duration) {
        return Err(Error::failed(
            "The selected time range is empty. The start must be before the end and within \
             the video.",
        ));
    }
    let trim: Option<TimeRange> = args::trim_range(start, end, info.duration);
    let profile = args::profile(
        &manifest.video_codec,
        &manifest.video_container,
        &manifest.video_quality,
    );

    // The model, before anything is decoded.
    let custom_dir = app.store.custom_models_path();
    let model = models::locate(&manifest.model, custom_dir.as_deref(), &app.paths)?;
    // The mixture of the model family, when there is something to mix.
    let auto = model.id == family::AUTO_ID;
    let members = auto
        .then(|| family::available(&app.paths))
        .filter(|members| members.real.is_some() || members.anime.is_some())
        .map(Arc::new);
    let differential = Differential::of(manifest.differential.as_deref().unwrap_or_default());
    let size = (info.width, info.height);
    let options = Options {
        size: Size::Native,
        tile: manifest.tile_size,
        tta: manifest.tta_mode,
        gpu: manifest.gpu_id.clone(),
        keep_alpha: false,
    };
    let level = effort_of(&manifest);
    let mixing = effort::video_plan(level, &model.id);
    let loaded = Mixed::load(app, job, &model, &options, size, mixing, hooks.warning);
    let frames = match loaded {
        Ok(frames) => Some(frames),
        Err(Error::Unsupported(_)) => None,
        Err(error) => return Err(error),
    };
    let custom_width = manifest
        .custom_width
        .parse::<u32>()
        .ok()
        .filter(|&w| w > 0 && manifest.use_custom_width);
    let scale = manifest
        .scale
        .parse::<u32>()
        .ok()
        .filter(|&s| s > 0)
        .unwrap_or(4);
    let (target, scale_label) = match custom_width {
        Some(width) => (
            Size::Width(width).target(size.0, size.1, 1),
            format!("{width}px"),
        ),
        None => (
            Size::Scale(scale).target(size.0, size.1, 1),
            format!("{scale}x"),
        ),
    };
    let even = |side: u32| side.saturating_add(side & 1);

    // The encoder.
    let caps = app.state::<Capabilities>();
    let fits = |name: &str| caps.fits(&ffmpeg, name, even(target.0), even(target.1));
    let software = profile.software_encoder();
    let mut hardware = None;
    if manifest.use_hardware_encoding {
        let available = caps.hardware_encoders(&ffmpeg);
        if let Some(name) = ffmpeg::hardware_encoder(profile.codec, &available) {
            if fits(&name) {
                hardware = Some(name);
            } else {
                (hooks.warning)(&format!(
                    "{name} cannot encode {}x{}. Using the slower {software} instead.",
                    even(target.0),
                    even(target.1)
                ));
            }
        }
        // The segments are copied together, so they need one encoder.
        match manifest.used_encoder.as_deref() {
            Some(previous) if resume && previous == software => hardware = None,
            Some(previous)
                if resume && available.iter().any(|e| e == previous) && fits(previous) =>
            {
                hardware = Some(previous.to_string());
            }
            _ => {}
        }
    }
    let encoder = hardware.unwrap_or_else(|| software.to_string());

    // Interpolation.
    let factor = manifest.frame_interpolation.max(1);
    let rife =
        ffmpeg::find_rife(app).filter(|_| factor > 1 && manifest.interpolation_engine != "ffmpeg");
    let use_files = frames.is_none() || rife.is_some();
    let segmented = resumable || use_files;

    // Names and folders.
    if !resume {
        manifest.session_id = session::new_id();
    }
    let name = args::output_name(
        &input,
        &effort::name_of(level, &manifest.model),
        &scale_label,
        factor,
        trim,
        profile.container,
    );
    let output_file = Some(PathBuf::from(&manifest.output_file))
        .filter(|path| resume && !manifest.output_file.is_empty() && !path.exists())
        .unwrap_or_else(|| unique_path(&out_dir, &name));
    let partial = out_dir.join(format!(
        "upscayl-part-{}.{}",
        manifest.session_id, profile.container
    ));
    let mut temporary = None;
    let mut unsaved = Unsaved(None);
    let folder = if resumable {
        if _held.is_none() {
            _held = Some(session::hold(app, &manifest.session_id, Some(job))?);
        }
        let folder = session::folder(app, &manifest.session_id)?;
        std::fs::create_dir_all(&folder)?;
        if !resume {
            unsaved.0 = Some(folder.clone());
        }
        folder
    } else {
        let temp = app.temp.create(&app.paths.temp, "upscayl-video-")?;
        temporary.insert(temp).path().to_path_buf()
    };

    let starts_later = trim.is_some_and(|t| t.start > 0.0);
    let keep_audio = manifest.keep_audio;
    let lost = info
        .source_streams
        .as_ref()
        .is_some_and(|s| streams::loses_subtitles(s, profile.container));
    if lost {
        (hooks.warning)(&format!(
            "Some subtitles cannot be stored in {} files. Choose MKV to keep all of them.",
            profile.container.to_uppercase()
        ));
    }
    let maps = stream_args(
        job,
        &ffmpeg,
        &input,
        &media,
        &profile,
        keep_audio,
        starts_later,
        &folder,
    )?;
    let with_audio = keep_audio && info.has_audio;
    let stream_input = (maps.is_some() || with_audio).then(|| StreamInput {
        input: input.clone(),
        trim,
        args: maps,
    });

    let color = info.color.clone().unwrap_or_default();
    let tone_map = probe::is_hdr(&color) && caps.tone_maps(&ffmpeg);
    if probe::is_hdr(&color) && !tone_map {
        (hooks.warning)(
            "This is an HDR video, but this FFmpeg build cannot tone-map it (zscale and \
             tonemap filters are missing). Colours of the result may look washed out.",
        );
    }

    // What is already there.
    let segment_frames = if segmented { SEGMENT } else { u64::MAX };
    let segments = folder.join("segments");
    std::fs::create_dir_all(&segments)?;
    let engine = match &frames {
        Some(_) => format!("upn-engine {}", env!("CARGO_PKG_VERSION")),
        None => format!("external {}", env!("CARGO_PKG_VERSION")),
    };
    let hash = if resumable {
        let second = frames.as_ref().and_then(Mixed::anime_model);
        let changes = mixing
            != VideoPlan {
                anime: 0,
                mirror: false,
                restore: false,
            };
        model_hash(
            &model,
            members.as_deref(),
            changes.then_some((level, mixing, second)),
        )
    } else {
        String::new()
    };
    if resume && !manifest.completed_chunks.is_empty() {
        let previous = manifest.used_encoder.clone().or_else(|| {
            let first = *manifest.completed_chunks.first()?;
            let file = segments.join(format!("seg_{first:05}.{}", profile.container));
            ffmpeg::encoder_of(&ffprobe, &file)
        });
        let other_encoder = previous.filter(|p| *p != encoder);
        let same = manifest.model_hash.as_deref() == Some(hash.as_str())
            && manifest.pipeline_version == Some(session::PIPELINE)
            && manifest.chunk_size == SEGMENT
            && manifest.engine.as_deref() == Some(engine.as_str());
        if let Some(previous) = &other_encoder {
            (hooks.warning)(&format!(
                "The encoder of this session ({previous}) is not available. Finished parts are \
                 processed again with {encoder}."
            ));
        } else if !same {
            (hooks.warning)(
                "The model or the app changed since this session was started. Finished parts \
                 are processed again.",
            );
        }
        if other_encoder.is_some() || !same {
            manifest.completed_chunks.clear();
            manifest.segment_frames.clear();
            manifest.skipped_duplicate_frames = 0;
        }
    }
    let anime = frames.as_ref().map_or(0, Mixed::anime_weight);
    // The external programs neither mix nor restore.
    let mirrored = frames.is_some() && mixing.mirror;
    let restored = frames.is_some() && mixing.restore;
    let mut plan = Plan {
        ffmpeg: ffmpeg.clone(),
        decode_hardware: None,
        decode_software: Default::default(),
        size,
        target,
        fps_rational: info.fps_rational.clone(),
        fps: info.fps,
        sar: media.sar,
        profile,
        encoder: encoder.clone(),
        factor,
        rife,
        dedup: manifest.deduplicate_frames,
        differential,
        members,
        anime,
        restore: restored,
        per: segment_frames,
        segments: segments.clone(),
        single: (!segmented).then(|| (partial.clone(), stream_input.clone())),
        gpu: manifest.gpu_id.clone(),
    };
    let decode = Decode {
        input: &input,
        stream: media.stream,
        trim,
        fps: &info.fps_rational,
        color: &color,
        tone_map,
        size,
    };
    // A session that fell back to software stays there.
    let sw_only = resume && manifest.decode_mode.as_deref() == Some("sw");
    plan.decode_hardware = (!sw_only).then(|| args::decode(&decode, true));
    plan.decode_software = args::decode(&decode, false);

    // A segment counts when its file is there; a lost one is made again.
    work::remove_parts(&segments);
    let listed = std::mem::take(&mut manifest.completed_chunks);
    for index in listed {
        let there = std::fs::metadata(plan.segment(index)).is_ok_and(|m| m.len() > 0);
        if there && manifest.segment_frames.contains_key(&index) {
            manifest.completed_chunks.push(index);
        } else {
            manifest.segment_frames.remove(&index);
        }
    }
    let done: BTreeSet<u64> = manifest.completed_chunks.iter().copied().collect();

    let estimate = match trim {
        Some(t) => ((t.end - t.start) * info.fps).round().max(1.0) as u64,
        None if resume => manifest.total_frames,
        None => info.estimated_frames,
    };
    if !resume {
        manifest.fps = info.fps;
        manifest.fps_rational = info.fps_rational.clone();
        manifest.duration = info.duration;
        manifest.has_audio = info.has_audio;
        manifest.created_at = session::now_ms() as f64;
        manifest.source_size = Some(stamp.0);
        manifest.source_mtime_ms = Some(stamp.1);
    }
    manifest.version = Some(session::VERSION);
    manifest.pipeline_version = Some(session::PIPELINE);
    manifest.engine = Some(engine);
    manifest.model_hash = Some(hash);
    manifest.decode_mode = Some(if sw_only { "sw" } else { "hw" }.into());
    manifest.used_encoder = Some(encoder.clone());
    manifest.output_file = output_file.to_string_lossy().into_owned();
    manifest.total_frames = estimate;
    manifest.chunk_size = SEGMENT;
    manifest.total_chunks = estimate.div_ceil(SEGMENT);

    let folder_of_session = resumable.then(|| folder.clone());
    if let Some(folder) = &folder_of_session {
        session::save(folder, &mut manifest)?;
        unsaved.0 = None;
    }
    let session_id = resumable.then(|| manifest.session_id.clone());
    let ledger = Ledger {
        app,
        manifest: Mutex::new(manifest),
        folder: folder_of_session,
        events: hooks.segments,
        skipped: Mutex::default(),
    };

    let kills = Kills::default();
    let other = kills.clone();
    let _tracked = job.track(move || other.all());
    let seen = Arc::new(Decoded::default());
    // A finished short segment with all before it is the whole video.
    let complete = {
        let manifest = lock(&ledger.manifest);
        manifest
            .segment_frames
            .iter()
            .find(|(_, &count)| count < SEGMENT)
            .is_some_and(|(&last, _)| (1..=last).all(|i| done.contains(&i)))
    };
    let finished_before: u64 = lock(&ledger.manifest).segment_frames.values().sum();
    let mut report = Report::new(hooks.progress, factor, session_id, estimate, segment_frames);

    let outcome = (|| -> Result<u64> {
        if !complete {
            let work = Work {
                job,
                plan: &plan,
                ledger: &ledger,
                done: done.clone(),
                seen: seen.clone(),
                kills: kills.clone(),
            };
            report.emit(Stage::Extracting, 0.02, 0, 0, "Extracting frames... 0%");
            let mut watch = |read: u64, written: u64| {
                report.frames(read, finished_before + written, written);
            };
            match frames {
                Some(frames) if plan.rife.is_none() => work.through_memory(frames, &mut watch)?,
                Some(frames) => {
                    work.through_files(FilesModel::Engine(Box::new(frames)), &mut watch)?
                }
                None => {
                    let warning = &mut hooks.warning;
                    let total = estimate.div_ceil(SEGMENT);
                    let mut retry = |chunk: u64, tile: u32| {
                        warning(&format!(
                            "The GPU ran out of memory (vkAllocateMemory failed). Retrying \
                             video chunk {chunk}/{total} with tile size {tile}px..."
                        ));
                    };
                    let external = FilesModel::External {
                        tools: app.upscalers.tools(),
                        model: model.clone(),
                        tile: options.tile,
                        tta: options.tta,
                        threads: lock(&ledger.manifest).threads.clone(),
                        retry: &mut retry,
                    };
                    work.through_files(external, &mut watch)?;
                }
            }
        }
        // The one encoder of a job without segments was closed by the pipeline.
        let read = seen.frames.load(Ordering::SeqCst);
        let total = if complete { finished_before } else { read };
        job.check()?;
        if total == 0 {
            return Err(Error::failed(
                "No frames were extracted from the video. Check that FFmpeg supports this \
                 video's codec.",
            ));
        }
        Ok(total)
    })();

    let software = seen.software.load(Ordering::SeqCst) && !complete;
    if let (true, Some(folder)) = (software, &ledger.folder) {
        let mut manifest = lock(&ledger.manifest);
        manifest.decode_mode = Some("sw".into());
        session::save(folder, &mut manifest)?;
    }
    let finish = outcome.and_then(|total| {
        report.emit(Stage::Encoding, 0.975, total, 0, "Finalizing video...");
        if segmented {
            join(
                job,
                &ledger,
                &plan,
                &folder,
                stream_input.as_ref(),
                &partial,
            )?;
        }
        job.check()?;
        let file = publish(&partial, output_file.clone())?;
        Ok((total, file))
    });
    let (total, file) = match finish {
        Ok(done) => done,
        Err(error) => {
            kills.all();
            work::remove_file(&partial);
            work::remove_parts(&segments);
            job.check()?;
            return Err(error);
        }
    };
    // Some files decode only in part without saying so.
    if total + 2 < estimate && total * 20 < estimate * 19 {
        (hooks.warning)(&format!(
            "Only {total} of about {estimate} frames could be read from the video. The result \
             may be shorter than the original."
        ));
    }
    let skipped = lock(&ledger.manifest).skipped_duplicate_frames
        + lock(&ledger.skipped).values().sum::<u64>();
    if let Some(folder) = &ledger.folder {
        session::remove_folder(folder);
    }
    if let Some(id) = replaced {
        session::discard(app, &id);
    }
    report.emit(
        Stage::Encoding,
        1.0,
        total,
        0,
        "Video upscaled successfully!",
    );
    let used = if factor > 1 {
        Some(if plan.rife.is_some() {
            "rife"
        } else {
            "ffmpeg-mci"
        })
    } else {
        None
    };
    // What this run looked at; nothing when all segments were there already.
    let tally = *lock(&seen.tally);
    let models_used = (auto && tally.frames > 0).then(|| {
        let whole = 4 * u64::from(WHOLE) * tally.frames;
        let share = |part: u64| part as f64 / whole as f64;
        let (real, anime) = (share(tally.real), share(tally.anime));
        ModelsUsed {
            real,
            anime,
            core: (1.0 - real - anime).max(0.0),
        }
    });
    let reused_share = (tally.pixels > 0 && plan.differential != Differential::Off)
        .then(|| tally.reused as f64 / tally.pixels as f64);
    // Only the speed of a single model says something about another job.
    if tally.pixels > 0 && anime == 0 && !mirrored && !restored {
        // For the estimate of the next job; the whole of it, reading and writing too.
        crate::estimate::record_video(
            &app.paths.data,
            &model.id,
            &payload.gpu_id,
            payload.tta_mode,
            tally.pixels,
            started.elapsed(),
        );
    }
    Ok(VideoDoneInfo {
        output_path: file.to_string_lossy().into_owned(),
        input_path: input.to_string_lossy().into_owned(),
        file_size: std::fs::metadata(&file).map_or(0, |m| m.len()),
        duration_ms: started.elapsed().as_millis() as u64,
        total_frames: total * u64::from(factor),
        model: model.id,
        scale_label,
        codec: profile.codec.into(),
        container: profile.container.into(),
        used_encoder: encoder,
        skipped_duplicate_frames: skipped,
        interpolation_factor: (factor > 1).then_some(factor),
        interpolation_engine_used: used.map(str::to_string),
        trimmed_range: trim,
        models_used,
        reused_share,
    })
}
