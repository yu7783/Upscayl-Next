//! Where FFmpeg and RIFE are, and what this FFmpeg can do.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::jobs::{lock, JobContext};
use crate::process::{self, find_executable};
use crate::types::FfmpegStatus;
use crate::App;

/// The answers of this FFmpeg, asked once for the life of the app.
#[derive(Default)]
pub struct Capabilities {
    encoders: Mutex<HashMap<PathBuf, Vec<String>>>,
    sizes: Mutex<HashMap<(PathBuf, String, u32, u32), bool>>,
    tone_map: Mutex<HashMap<PathBuf, bool>>,
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The folder where the app installs FFmpeg.
pub fn install_dir(app: &App) -> PathBuf {
    app.paths.data.join("ffmpeg")
}

fn variable(name: &str) -> Option<PathBuf> {
    let value = std::env::var(name).ok()?;
    find_executable(value.trim()).filter(|path| path.is_file())
}

/// `ffmpeg` or `ffprobe`: the environment, next to upscayl-bin, the copy of the
/// app, the PATH. Always an absolute path.
pub fn find(app: &App, name: &str) -> Option<PathBuf> {
    let file = exe(name);
    variable(&format!("UPSCAYL_{}_PATH", name.to_ascii_uppercase()))
        .or_else(|| Some(app.paths.bin_dir().join(&file)).filter(|p| p.is_file()))
        .or_else(|| Some(install_dir(app).join(&file)).filter(|p| p.is_file()))
        .or_else(|| find_executable(name))
}

pub fn find_rife(app: &App) -> Option<PathBuf> {
    let file = exe("rife-ncnn-vulkan");
    variable("UPSCAYL_RIFE_PATH")
        .or_else(|| Some(app.paths.bin_dir().join(&file)).filter(|p| p.is_file()))
        .or_else(|| find_executable("rife-ncnn-vulkan"))
}

/// Run a short question and give its standard output, none when it failed.
fn ask(program: &Path, args: &[&str], seconds: u64, job: Option<&JobContext>) -> Option<String> {
    let mut command = process::command(program);
    command.args(args);
    let result = process::run(command, Duration::from_secs(seconds), job).ok()?;
    result.status.success().then(|| result.stdout_text())
}

pub fn version(program: &Path, seconds: u64) -> Option<String> {
    let text = ask(program, &["-version"], seconds, None)?;
    let line = text.lines().next().unwrap_or("").trim();
    let mut words = line.split_whitespace();
    let version = words
        .find(|w| w.eq_ignore_ascii_case("version"))
        .and_then(|_| words.next());
    Some(match version {
        Some(version) => version.to_string(),
        None if line.is_empty() => "detected".into(),
        None => line.to_string(),
    })
}

/// Encodes one black frame of this size: a listed encoder can lack its driver,
/// and hardware encoders have a largest size.
fn encodes(ffmpeg: &Path, encoder: &str, width: u32, height: u32, seconds: u64) -> bool {
    let source = format!("color=c=black:s={width}x{height}:d=0.04");
    let args = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        &source,
        "-frames:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ];
    ask(ffmpeg, &args, seconds, None).is_some()
}

impl Capabilities {
    /// The hardware encoders that work, at most one for H.264 and one for H.265.
    pub fn hardware_encoders(&self, ffmpeg: &Path) -> Vec<String> {
        if let Some(found) = lock(&self.encoders).get(ffmpeg) {
            return found.clone();
        }
        let listed = ask(ffmpeg, &["-hide_banner", "-encoders"], 5, None).unwrap_or_default();
        let candidates: &[&str] = if cfg!(target_os = "macos") {
            &["h264_videotoolbox", "hevc_videotoolbox"]
        } else {
            &[
                "h264_nvenc",
                "hevc_nvenc",
                "h264_amf",
                "hevc_amf",
                "h264_qsv",
                "hevc_qsv",
            ]
        };
        let mut found: Vec<String> = Vec::new();
        for encoder in candidates.iter().filter(|e| listed.contains(**e)) {
            let family = &encoder[..5];
            if !found.iter().any(|f| f.starts_with(family)) && encodes(ffmpeg, encoder, 256, 256, 4)
            {
                found.push(encoder.to_string());
            }
        }
        lock(&self.encoders).insert(ffmpeg.into(), found.clone());
        found
    }

    pub fn fits(&self, ffmpeg: &Path, encoder: &str, width: u32, height: u32) -> bool {
        let key = (ffmpeg.to_path_buf(), encoder.to_string(), width, height);
        if let Some(fits) = lock(&self.sizes).get(&key) {
            return *fits;
        }
        let fits = encodes(ffmpeg, encoder, width, height, 15);
        lock(&self.sizes).insert(key, fits);
        fits
    }

    pub fn tone_maps(&self, ffmpeg: &Path) -> bool {
        if let Some(found) = lock(&self.tone_map).get(ffmpeg) {
            return *found;
        }
        let filters = ask(ffmpeg, &["-hide_banner", "-filters"], 10, None).unwrap_or_default();
        let found = filters.contains(" zscale ") && filters.contains(" tonemap ");
        lock(&self.tone_map).insert(ffmpeg.into(), found);
        found
    }
}

/// The best listed encoder for the codec; there is none for VP9.
pub fn hardware_encoder(codec: &str, available: &[String]) -> Option<String> {
    let prefix = match codec {
        "h264" => "h264_",
        "h265" => "hevc_",
        _ => return None,
    };
    ["nvenc", "amf", "qsv", "videotoolbox"]
        .iter()
        .map(|family| format!("{prefix}{family}"))
        .find(|name| available.contains(name))
}

/// The encoder that wrote a file, for sessions that did not record it.
pub fn encoder_of(ffprobe: &Path, file: &Path) -> Option<String> {
    let file = file.to_str()?;
    let args = [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream_tags=encoder",
        "-of",
        "default=nw=1:nk=1",
        file,
    ];
    let text = ask(ffprobe, &args, 15, None)?;
    text.split_whitespace().nth(1).map(str::to_string)
}

pub fn status(app: &App) -> FfmpegStatus {
    let works = |path: Option<PathBuf>| {
        path.and_then(|path| version(&path, 5).map(|version| (path, version)))
    };
    let ffmpeg = works(find(app, "ffmpeg"));
    let ffprobe = works(find(app, "ffprobe"));
    let rife = find_rife(app);
    let text = |path: &Path| path.to_string_lossy().into_owned();
    FfmpegStatus {
        available: ffmpeg.is_some() && ffprobe.is_some(),
        can_install: cfg!(all(windows, target_arch = "x86_64")),
        has_ffmpeg: ffmpeg.is_some(),
        has_ffprobe: ffprobe.is_some(),
        version: ffmpeg.as_ref().map(|(_, version)| version.clone()),
        hw_encoders: ffmpeg.as_ref().map_or_else(Vec::new, |(path, _)| {
            app.state::<Capabilities>().hardware_encoders(path)
        }),
        ffmpeg_path: ffmpeg.as_ref().map(|(path, _)| text(path)),
        ffprobe_path: ffprobe.as_ref().map(|(path, _)| text(path)),
        has_rife: rife.is_some(),
        rife_path: rife.as_deref().map(text),
    }
}
