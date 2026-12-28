//! Times upscayl-bin, the engine of version 2.1.2, with the options that the
//! app passes to it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use image::RgbaImage;

use crate::report::Failure;

/// upscayl-bin ended with a failure status. ncnn does not always say why, so it
/// counts as a failure of the GPU.
#[derive(Debug)]
pub struct Crashed(pub String);

impl fmt::Display for Crashed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "upscayl-bin failed: {}", self.0)
    }
}

impl std::error::Error for Crashed {}

/// The line in which ncnn reports a lost device, often with exit code 0: a
/// Vulkan call that returned -4 (VK_ERROR_DEVICE_LOST).
fn lost_device(stderr: &str) -> Option<&str> {
    stderr.lines().map(str::trim).find(|line| {
        line.contains("vk")
            && line.split(" failed ").skip(1).any(|code| {
                code.strip_prefix("-4")
                    .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
            })
    })
}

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
    ) -> Result<f64, Failure> {
        let (input, output) = (self.dir.join("in.png"), self.dir.join("out.png"));
        picture.save(&input)?;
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
    ) -> Result<f64, Failure> {
        let (input, output) = (self.dir.join("frames"), self.dir.join("done"));
        for dir in [&input, &output] {
            std::fs::create_dir_all(dir)?;
        }
        let rgb = image::DynamicImage::ImageRgba8(picture.clone()).to_rgb8();
        for index in 0..count {
            let path = input.join(format!("frame_{index:08}.jpg"));
            rgb.save(path)?;
        }
        // The threads that version 2 gave upscayl-bin for video frames.
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let (load, save) = ((cores / 2).clamp(1, 4), cores.div_ceil(2).clamp(2, 6));
        let threads = format!("{load}:{}:{save}", cores.min(2));
        let args = ["-f", "jpg", "-c", "0", "-j", &threads];
        let seconds = self.run(model, &input, &output, &args, limit)?;
        let written = std::fs::read_dir(&output).map_or(0, |files| files.count());
        if written == count as usize {
            Ok(seconds / f64::from(count))
        } else {
            Err(format!("upscayl-bin wrote {written} of {count} frames").into())
        }
    }

    fn run(
        &self,
        model: &str,
        input: &Path,
        output: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<f64, Failure> {
        // A file, not a pipe: a full pipe would block the process.
        let errors = self.dir.join("stderr.txt");
        let stderr = std::fs::File::create(&errors)?;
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
            .stderr(stderr)
            .spawn()?;
        let (status, seconds) = loop {
            if let Some(status) = child.try_wait()? {
                break (Some(status), start.elapsed().as_secs_f64());
            }
            if start.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                break (None, 0.0);
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let stderr = std::fs::read(&errors).unwrap_or_default();
        if let Some(line) = lost_device(&String::from_utf8_lossy(&stderr)) {
            return Err(upn_engine::Error::DeviceLost(line.into()).into());
        }
        match status {
            Some(status) if status.success() => Ok(seconds),
            Some(status) => Err(Crashed(status.to_string()).into()),
            None => Err(format!("stopped after {} seconds", limit.as_secs()).into()),
        }
    }
}

impl Drop for Baseline {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_device_is_found_in_the_messages() {
        for line in ["vkQueueSubmit failed -4", "vkWaitForFences failed -4"] {
            let stderr = format!("[0 GPU]  queueC=2[8]\r\n0.00%\r\n{line}\r\n50.00%\r\n");
            assert_eq!(lost_device(&stderr), Some(line));
        }
        for stderr in [
            "",
            "0.00%\n100.00%\n",
            "vkAllocateMemory failed -2",
            "vkQueueSubmit failed -40",
            "decode image failed -4.png",
        ] {
            assert_eq!(lost_device(stderr), None, "{stderr}");
        }
    }
}
