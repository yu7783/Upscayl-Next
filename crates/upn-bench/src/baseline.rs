//! Times upscayl-bin, the engine of version 2.1.2, with the options that the
//! app passes to it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use image::RgbaImage;

pub struct Baseline {
    binary: PathBuf,
    models: PathBuf,
    gpu: usize,
    dir: PathBuf,
}

impl Baseline {
    pub fn find(root: &Path, models: &Path, gpu: usize) -> Option<Baseline> {
        let binary = [
            "upscayl-bin.exe",
            "resources/win/bin/upscayl-bin.exe",
            "resources/linux/bin/upscayl-bin",
        ]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file() && (path.extension().is_some() == cfg!(windows)))?;
        let dir = std::env::temp_dir().join(format!("upn-bench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        Some(Baseline {
            binary,
            models: models.to_path_buf(),
            gpu,
            dir,
        })
    }

    /// One PNG with the option "x2", from the start of the process to the file.
    pub fn picture(
        &self,
        model: &str,
        picture: &RgbaImage,
        limit: Duration,
    ) -> Result<f64, String> {
        let (input, output) = (self.dir.join("in.png"), self.dir.join("out.png"));
        picture.save(&input).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&output);
        let mut args = vec!["-f", "png", "-c", "0"];
        if !model.ends_with("-x2") {
            args.extend(["-s", "2"]);
        }
        let seconds = self.run(model, &input, &output, &args, limit)?;
        if output.is_file() {
            Ok(seconds)
        } else {
            Err("upscayl-bin wrote no picture".into())
        }
    }

    /// A folder of JPEG frames, like a part of a video. Seconds per frame.
    pub fn frames(
        &self,
        model: &str,
        picture: &RgbaImage,
        count: u32,
        limit: Duration,
    ) -> Result<f64, String> {
        let (input, output) = (self.dir.join("frames"), self.dir.join("done"));
        for dir in [&input, &output] {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let rgb = image::DynamicImage::ImageRgba8(picture.clone()).to_rgb8();
        for index in 0..count {
            let path = input.join(format!("frame_{index:08}.jpg"));
            rgb.save(path).map_err(|e| e.to_string())?;
        }
        // getVideoThreadCount() in common/video-upscayl-helpers.ts
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let (load, save) = ((cores / 2).clamp(1, 4), cores.div_ceil(2).clamp(2, 6));
        let threads = format!("{load}:{}:{save}", cores.min(2));
        let args = ["-f", "jpg", "-c", "0", "-j", &threads];
        let seconds = self.run(model, &input, &output, &args, limit)?;
        let written = std::fs::read_dir(&output).map_or(0, |files| files.count());
        if written == count as usize {
            Ok(seconds / f64::from(count))
        } else {
            Err(format!("upscayl-bin wrote {written} of {count} frames"))
        }
    }

    fn run(
        &self,
        model: &str,
        input: &Path,
        output: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<f64, String> {
        let start = Instant::now();
        let mut child = Command::new(&self.binary)
            .arg("-i")
            .arg(input)
            .arg("-o")
            .arg(output)
            .arg("-m")
            .arg(&self.models)
            .args(["-n", model, "-g", &self.gpu.to_string()])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return if status.success() {
                    Ok(start.elapsed().as_secs_f64())
                } else {
                    Err(format!("upscayl-bin failed: {status}"))
                };
            }
            if start.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("stopped after {} seconds", limit.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Baseline {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
