//! An animated GIF stays an animated GIF: every frame keeps its own time,
//! transparent areas stay transparent and the number of loops is kept. FFmpeg
//! takes it apart and puts it together.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::pipeline::{upscale_all, Item, Tick, Work};
use super::{Report, Run};
use crate::jobs::{JobContext, JobKind};
use crate::output::{resolve_path, unique_path, Staged};
use crate::process::{self, find_executable};
use crate::types::{ImageFormat, TimeRange, VideoDoneInfo, VideoProgressInfo, VideoUpscaylPayload};
use crate::upscale::Size;
use crate::{channels, App, Error, Result};

/// The delay of a frame without one, in hundredths of a second.
const DEFAULT_DELAY: u32 = 10;
/// GIF stores a delay in 16 bits.
const MAX_DELAY: u32 = 65535;
const LIMIT: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame {
    name: String,
    /// Hundredths of a second, as in the file.
    delay: u32,
}

/// The frames visible between `start` and `end` (seconds), shortened to fit.
fn trim_frames(frames: Vec<Frame>, start: f64, end: f64) -> Vec<Frame> {
    let centiseconds = |s: f64| (s * 100.0).round() as i64;
    let (from, to) = (centiseconds(start), centiseconds(end));
    let mut position = 0;
    frames
        .into_iter()
        .filter_map(|mut frame| {
            let after = position + i64::from(frame.delay);
            let visible = after.min(to) - position.max(from);
            position = after;
            (visible > 0).then(|| {
                frame.delay = visible as u32;
                frame
            })
        })
        .collect()
}

/// Make one longer frame of frames that repeat the previous picture.
fn merge_repeated(frames: Vec<Frame>, same: impl Fn(&str, &str) -> bool) -> Vec<Frame> {
    let mut result: Vec<Frame> = Vec::new();
    let mut previous: Option<String> = None;
    for frame in frames {
        let name = frame.name.clone();
        match result.last_mut() {
            Some(last)
                if previous.as_deref().is_some_and(|p| same(p, &name))
                    && last.delay + frame.delay <= MAX_DELAY =>
            {
                last.delay += frame.delay;
            }
            _ => result.push(frame),
        }
        previous = Some(name);
    }
    result
}

/// The FFmpeg concat list that shows every frame for its own time.
fn concat_list(frames: &[Frame], folder: &Path) -> String {
    let folder = folder
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', "'\\''");
    let mut list = String::from("ffconcat version 1.0\n");
    for Frame { name, delay } in frames {
        // The frame rate sets the clock to 1/100 s, which GIF uses as well.
        list += &format!(
            "file '{folder}/{name}'\noption framerate 100\nduration {:.2}\n",
            f64::from(*delay) / 100.0
        );
    }
    list
}

/// `-loop` of FFmpeg counts repetitions (0 = forever, -1 = none); a GIF says
/// how often it repeats, or nothing when it plays once.
fn loop_argument(gif: &[u8]) -> i32 {
    const BLOCK: &[u8] = b"NETSCAPE2.0\x03\x01";
    let found = gif.windows(BLOCK.len()).position(|w| w == BLOCK);
    let count = found.and_then(|at| gif.get(at + BLOCK.len()..at + BLOCK.len() + 2));
    match count {
        Some(count) => i32::from(u16::from_le_bytes([count[0], count[1]])),
        None => -1,
    }
}

/// The filters of the last step. GIF pixels are either visible or not, so
/// enlarged outlines look like stairs; rounding the mask first smooths them.
/// This much keeps single pixels alive.
fn palette_filter(scale: f64) -> String {
    let smooth = if scale > 1.0 {
        format!(
            "[0:v]format=gbrap,gblur=sigma={:.2}:planes=8,format=rgba[smooth];[smooth]",
            scale * 0.45
        )
    } else {
        "[0:v]".to_string()
    };
    smooth + "[1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle:alpha_threshold=128"
}

/// FFmpeg or FFprobe, as version 2 looks for them.
fn tool(app: &App, name: &str) -> Option<PathBuf> {
    let variable = format!("UPSCAYL_{}_PATH", name.to_uppercase());
    let explicit = std::env::var_os(variable)
        .map(|v| PathBuf::from(v.to_string_lossy().trim()))
        .filter(|p| p.is_file());
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    explicit
        .or_else(|| {
            [app.paths.bin_dir(), app.paths.data.join("ffmpeg")]
                .iter()
                .map(|folder| folder.join(&file))
                .find(|p| p.is_file())
        })
        .or_else(|| find_executable(name))
        .map(|p| resolve_path(&p))
}

fn ffmpeg(command: Command, job: &JobContext) -> Result<Vec<u8>> {
    let result = process::run(command, LIMIT, Some(job))?;
    if result.status.success() {
        return Ok(result.stdout);
    }
    let text = result.stderr_text();
    let lines: Vec<&str> = text.trim().lines().collect();
    Err(Error::Failed(format!(
        "FFmpeg could not process the GIF. {}",
        lines[lines.len().saturating_sub(2)..].join(" | ")
    )))
}

struct Progress<'a> {
    report: &'a mut dyn FnMut(&VideoProgressInfo),
}

impl Progress<'_> {
    /// `stage` counts from 1: extracting, upscaling, encoding.
    fn send(&mut self, stage: u32, fraction: f64, message: &str, frames: (usize, usize)) {
        let name = ["extracting", "upscaling", "encoding"][stage as usize - 1];
        (self.report)(&VideoProgressInfo {
            stage: name.into(),
            stage_index: stage,
            total_stages: 3,
            percent: (fraction * 100.0).round(),
            completed_frames: frames.0 as u64,
            total_frames: frames.1 as u64,
            chunk: 1,
            total_chunks: 1,
            message: message.into(),
            session_id: None,
        });
    }
}

fn upscale_gif(
    app: &App,
    job: &Arc<JobContext>,
    payload: &VideoUpscaylPayload,
    progress: &mut Progress,
) -> Result<VideoDoneInfo> {
    let started = Instant::now();
    let input = resolve_path(Path::new(&payload.video_path));
    let folder = resolve_path(Path::new(&payload.output_path));
    if payload.output_path.is_empty() || !folder.is_dir() {
        return Err(Error::Failed(format!(
            "The output folder does not exist or cannot be read: {}",
            folder.display()
        )));
    }
    let (Some(ffmpeg_path), Some(ffprobe_path)) = (tool(app, "ffmpeg"), tool(app, "ffprobe"))
    else {
        return Err(Error::failed(
            "FFmpeg was not found. Install FFmpeg to upscale animated GIFs.",
        ));
    };
    let unreadable = || Error::failed("The GIF could not be read.");
    let gif = std::fs::read(&input).map_err(|_| unreadable())?;
    if !gif.starts_with(b"GIF8") || gif.len() < 10 {
        return Err(unreadable());
    }
    let width = u16::from_le_bytes([gif[6], gif[7]]);
    let repeats = loop_argument(&gif);
    drop(gif);

    let work_folder = app.temp.create(&app.paths.temp, "upscayl-gif-")?;
    let frames_folder = work_folder.path().join("frames");
    let upscaled_folder = work_folder.path().join("upscaled");
    std::fs::create_dir(&frames_folder)?;
    std::fs::create_dir(&upscaled_folder)?;
    progress.send(1, 0.0, "Extracting frames...", (0, 0));
    let mut command = process::command(&ffmpeg_path);
    command
        .args(["-y", "-i"])
        .arg(&input)
        .args(["-map", "0:v:0", "-fps_mode", "passthrough"])
        .args(["-pix_fmt", "rgba", "-compression_level", "1"])
        .arg(frames_folder.join("frame_%08d.png"));
    ffmpeg(command, job)?;
    let mut names = std::fs::read_dir(&frames_folder)?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort();
    if names.is_empty() {
        return Err(Error::failed("The GIF contains no frames."));
    }

    let mut command = process::command(&ffprobe_path);
    command
        .args(["-v", "error", "-select_streams", "v:0"])
        .args(["-show_entries", "packet=duration_time", "-of", "json"])
        .arg(&input);
    let packets: serde_json::Value =
        serde_json::from_slice(&ffmpeg(command, job)?).map_err(|_| unreadable())?;
    let frames: Vec<Frame> = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let seconds = packets["packets"][i]["duration_time"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let delay = (seconds * 100.0).round().max(0.0) as u32;
            let delay = if delay > 0 { delay } else { DEFAULT_DELAY };
            Frame { name, delay }
        })
        .collect();

    let duration = frames.iter().map(|f| f64::from(f.delay)).sum::<f64>() / 100.0;
    let start = payload.trim_start_seconds.unwrap_or(0.0);
    let end = payload.trim_end_seconds;
    if end.unwrap_or(duration).min(duration) <= start {
        return Err(Error::failed(
            "The selected time range is empty. The start must be before the end and within the \
             video.",
        ));
    }
    let from = start.clamp(0.0, duration);
    let to = end.filter(|e| *e > 0.0).unwrap_or(duration).min(duration);
    let trim = (from > 0.0 || (duration - to).abs() >= 0.05).then_some(TimeRange {
        start: from,
        end: to,
    });
    let frames = match trim {
        Some(range) => trim_frames(frames, range.start, range.end),
        None => frames,
    };
    if frames.is_empty() {
        return Err(Error::failed("The selected time range contains no frames."));
    }
    let selected = frames.len();
    let content = |name: &str| std::fs::read(frames_folder.join(name)).ok();
    let frames = merge_repeated(frames, |a, b| content(a) == content(b));

    let size = match payload.custom_width {
        Some(width) if payload.use_custom_width => Size::Width(width),
        _ => Size::Scale(payload.scale),
    };
    let size_label = match size {
        Size::Width(width) => format!("{width}px"),
        _ => format!("{}x", payload.scale),
    };
    let items: Vec<Item> = frames
        .iter()
        .map(|frame| Item {
            input: frames_folder.join(&frame.name),
            output: upscaled_folder.join(&frame.name),
            record: None,
        })
        .collect();
    let count = items.len();
    let upscaling = |progress: &mut Progress, done: usize| {
        progress.send(
            2,
            0.05 + 0.85 * (done as f64 / count as f64),
            &format!("Upscaling frames... {done}/{count}"),
            (done, count),
        );
    };
    upscaling(progress, 0);
    let mut report = |message: Report| {
        if let Report::Warning(text) = message {
            if job.kind() == JobKind::Interactive {
                app.emit(channels::UPSCAYL_WARNING, text);
            }
        }
    };
    let mut run = Run::new(app, job, &mut report);
    let work = Work {
        model: super::render::model(&run, &payload.model)?,
        size,
        passes: 1,
        tile: payload.tile_size,
        tta: payload.tta_mode,
        gpu: payload.gpu_id.clone(),
        format: ImageFormat::Png,
        compression: 0,
        copy_metadata: false,
        face: None,
        face_required: false,
        threads: payload.threads.clone(),
        temp: work_folder.path().to_path_buf(),
    };
    let mut done = 0;
    upscale_all(&mut run, &work, &items, &mut |_, tick| {
        if let Tick::Finished { .. } = tick {
            done += 1;
            upscaling(progress, done);
        }
    })?;
    if let Some((frame, _)) = frames
        .iter()
        .zip(&items)
        .find(|(_, item)| !item.output.is_file())
    {
        return Err(Error::Failed(format!(
            "Expected upscaled frame was not produced: {}",
            frame.name
        )));
    }

    progress.send(3, 0.92, "Creating the GIF...", (count, count));
    let upscaled_width = image::ImageReader::open(&items[0].output)?
        .into_dimensions()
        .map_err(|_| unreadable())?
        .0;
    let scale = if width > 0 {
        f64::from(upscaled_width) / f64::from(width)
    } else {
        1.0
    };
    let list = work_folder.path().join("frames.txt");
    let palette = work_folder.path().join("palette.png");
    std::fs::write(&list, concat_list(&frames, &upscaled_folder))?;
    let concat = || {
        let mut command = process::command(&ffmpeg_path);
        command
            .args(["-y", "-f", "concat", "-safe", "0", "-i"])
            .arg(&list);
        command
    };
    // Two steps: doing both at once would hold every frame in memory.
    let mut command = concat();
    command
        .args(["-vf", "palettegen=reserve_transparent=1"])
        .args(["-update", "1", "-frames:v", "1"])
        .arg(&palette);
    ffmpeg(command, job)?;
    let name = format!(
        "{}_upscayl_{}_{size_label}.gif",
        input.file_stem().unwrap_or_default().to_string_lossy(),
        payload.model
    );
    let output = unique_path(&folder, &name);
    let staged = Staged::new(&output);
    let final_delay = frames.last().map_or(DEFAULT_DELAY, |f| f.delay);
    let mut command = concat();
    command
        .arg("-i")
        .arg(&palette)
        .arg("-lavfi")
        .arg(palette_filter(scale))
        .args(["-fps_mode", "passthrough", "-loop"])
        // 1 repetition means "play once more".
        .arg(repeats.to_string())
        .arg("-final_delay")
        .arg(final_delay.to_string())
        .arg(staged.path());
    ffmpeg(command, job)?;
    job.check()?;
    staged.commit()?;
    app.allow_file(&output);
    Ok(VideoDoneInfo {
        file_size: std::fs::metadata(&output)?.len(),
        output_path: output.to_string_lossy().into_owned(),
        input_path: input.to_string_lossy().into_owned(),
        duration_ms: started.elapsed().as_millis() as u64,
        total_frames: selected as u64,
        model: payload.model.clone(),
        scale_label: size_label,
        codec: "gif".into(),
        container: "gif".into(),
        used_encoder: "gif".into(),
        skipped_duplicate_frames: (selected - count) as u64,
        interpolation_factor: None,
        interpolation_engine_used: None,
        trimmed_range: trim,
    })
}

/// Upscale an animated GIF into a GIF. `Ok(None)` when the job was stopped.
pub fn run_gif(
    app: &App,
    job: &Arc<JobContext>,
    payload: &VideoUpscaylPayload,
    progress: &mut dyn FnMut(&VideoProgressInfo),
) -> Result<Option<VideoDoneInfo>> {
    let mut progress = Progress { report: progress };
    match upscale_gif(app, job, payload, &mut progress) {
        _ if job.stopped() => Ok(None),
        Ok(done) => {
            let frames = done.total_frames as usize;
            progress.send(3, 1.0, "GIF upscaled successfully!", (frames, frames));
            Ok(Some(done))
        }
        Err(Error::Stopped) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(delays: &[(&str, u32)]) -> Vec<Frame> {
        delays
            .iter()
            .map(|&(name, delay)| Frame {
                name: name.into(),
                delay,
            })
            .collect()
    }

    /// "GIF frames keep their own timing" of version 2.
    #[test]
    fn frames_keep_their_own_timing() {
        let all = frames(&[("a", 7), ("b", 13), ("c", 10)]);
        assert_eq!(
            trim_frames(all.clone(), 0.05, 0.1),
            frames(&[("a", 2), ("b", 3)])
        );
        assert_eq!(
            merge_repeated(all, |_, b| b != "c"),
            frames(&[("a", 20), ("c", 10)])
        );
        let long = frames(&[("a", 65000), ("b", 600)]);
        assert_eq!(merge_repeated(long.clone(), |_, _| true), long);
        assert_eq!(
            concat_list(&frames(&[("x.png", 7)]), Path::new("C:\\it's")),
            "ffconcat version 1.0\nfile 'C:/it'\\''s/x.png'\noption framerate 100\nduration 0.07\n"
        );
        assert_eq!(loop_argument(b"..NETSCAPE2.0\x03\x01\x00\x00\x00"), 0);
        assert_eq!(loop_argument(b"..NETSCAPE2.0\x03\x01\x02\x00\x00"), 2);
        assert_eq!(loop_argument(b"GIF89a"), -1);
        assert!(palette_filter(4.0).contains("sigma=1.80"));
        assert!(palette_filter(1.0).starts_with("[0:v][1:v]"));
    }
}
