//! FFmpeg installed from inside the app: one download of a fixed release, only
//! the two programs and the licence of it.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::channels;
use crate::tools::download::download_file;
use crate::types::{FfmpegInstallProgress, FfmpegStatus};
use crate::App;

use super::ffmpeg;

const URL: &str =
    "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
const SHA256: &str = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
/// The page treats an error with "abort" in it as a silent cancel.
const ABORTED: &str = "The download was aborted.";

#[derive(Default)]
pub struct Install {
    running: AtomicBool,
    cancel: AtomicBool,
}

pub fn cancel(app: &Arc<App>) {
    app.state::<Install>().cancel.store(true, Ordering::SeqCst);
}

struct Running(Arc<Install>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

pub fn install(app: &Arc<App>) -> Result<FfmpegStatus, String> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err("FFmpeg can only be installed from the app on Windows.".into());
    }
    let state = app.state::<Install>();
    if state.running.swap(true, Ordering::SeqCst) {
        return Err("FFmpeg is already being installed.".into());
    }
    let running = Running(state.clone());
    state.cancel.store(false, Ordering::SeqCst);
    let quit = state.clone();
    app.on_quit(move || quit.cancel.store(true, Ordering::SeqCst));

    let target = ffmpeg::install_dir(app);
    let work = target.with_extension("new");
    let _ = std::fs::remove_dir_all(&work);
    let result = fetch(app, &state, &work, &target);
    let _ = std::fs::remove_dir_all(&work);
    drop(running);
    result.map(|()| ffmpeg::status(app))
}

fn fetch(app: &App, state: &Install, work: &Path, target: &Path) -> Result<(), String> {
    let cancelled = || state.cancel.load(Ordering::SeqCst);
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let zip = work.join("ffmpeg.zip");
    let report = |stage: &str, percent: u32| {
        let progress = FfmpegInstallProgress {
            stage: stage.into(),
            percent,
        };
        app.emit(channels::INSTALL_FFMPEG_PROGRESS, progress);
    };
    let mut last = None;
    download_file(
        URL,
        &zip,
        SHA256,
        &mut |done, total| {
            let percent = (done.saturating_mul(100) / total.max(1)).min(100) as u32;
            let percent = if total == 0 { 0 } else { percent };
            if last != Some(percent) {
                last = Some(percent);
                report("downloading", percent);
            }
        },
        &cancelled,
    )?;
    report("installing", 100);
    let programs = work.join("programs");
    extract(&zip, &programs)?;
    let _ = std::fs::remove_file(&zip);
    for name in ["ffmpeg.exe", "ffprobe.exe"] {
        // Virus scanners can take their time with a new program.
        if ffmpeg::version(&programs.join(name), 120).is_none() {
            return Err(format!(
                "The downloaded {name} does not run on this computer."
            ));
        }
    }
    if cancelled() {
        return Err(ABORTED.into());
    }
    replace(&programs, target).map_err(|e| format!("Could not install FFmpeg: {e}"))
}

/// The name under which an entry of the package is kept: only
/// `<folder>/bin/ffmpeg.exe`, `.../ffprobe.exe` and `<folder>/LICENSE`, so that
/// no entry can choose its own path.
fn wanted(entry: &str) -> Option<&str> {
    let (_, rest) = entry.split_once('/')?;
    match rest {
        "bin/ffmpeg.exe" | "bin/ffprobe.exe" => rest.strip_prefix("bin/"),
        "LICENSE" | "LICENSE.txt" => Some(rest),
        _ => None,
    }
}

pub(super) fn extract(zip: &Path, to: &Path) -> Result<(), String> {
    let broken = |e: &dyn std::fmt::Display| format!("Could not unpack FFmpeg: {e}");
    let file = File::open(zip).map_err(|e| broken(&e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| broken(&e))?;
    std::fs::create_dir_all(to).map_err(|e| broken(&e))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| broken(&e))?;
        let Some(name) = wanted(entry.name()).map(str::to_string) else {
            continue;
        };
        let mut out = File::create(to.join(name)).map_err(|e| broken(&e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| broken(&e))?;
    }
    match ["ffmpeg.exe", "ffprobe.exe"]
        .iter()
        .find(|name| !to.join(name).is_file())
    {
        Some(name) => Err(format!("The FFmpeg package does not contain {name}.")),
        None => Ok(()),
    }
}

fn replace(from: &Path, target: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        let removed = match std::fs::remove_dir_all(target) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => std::fs::rename(from, target),
        };
        match removed {
            Err(_) if tries < 20 => std::thread::sleep(Duration::from_millis(250)),
            result => return result,
        }
        tries += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::testing::TempFolder;

    #[test]
    fn only_the_programs_and_the_licence_leave_the_package() {
        let folder = TempFolder::new("ffmpeg-zip");
        let path = folder.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in [
            "x/bin/ffmpeg.exe",
            "x/bin/ffprobe.exe",
            "x/LICENSE",
            "x/bin/ffplay.exe",
            "../evil.exe",
            "x/bin/../../evil.exe",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let out = folder.path().join("out");
        extract(&path, &out).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["LICENSE", "ffmpeg.exe", "ffprobe.exe"]);
        assert!(!folder.path().join("evil.exe").exists());

        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("x/bin/ffmpeg.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        let error = extract(&path, &folder.path().join("out2")).unwrap_err();
        assert!(error.contains("ffprobe.exe"), "{error}");
    }
}
