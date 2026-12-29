//! The arguments of the command line, as version 2 read them.

use upn_core::effort::Effort;
use upn_core::family::AUTO_ID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Image,
    Batch,
    Compare,
    Video,
    Blend,
    Models,
    Help,
    Version,
}

impl Command {
    fn named(name: &str) -> Option<Command> {
        Some(match name {
            "image" => Command::Image,
            "batch" => Command::Batch,
            "compare" => Command::Compare,
            "video" => Command::Video,
            "blend" => Command::Blend,
            "models" => Command::Models,
            "help" => Command::Help,
            "version" => Command::Version,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Args {
    pub command: Command,
    pub input: Option<String>,
    pub output: Option<String>,
    pub model: String,
    pub models: Vec<String>,
    /// For "Auto" only; None unless given.
    pub effort: Option<Effort>,
    pub scale: u32,
    /// "png", "jpg" or "webp".
    pub format: String,
    pub compression: u32,
    pub tile: u32,
    pub gpu: String,
    pub threads: Option<String>,
    pub tta: bool,
    pub double: bool,
    pub recursive: bool,
    pub overwrite: bool,
    pub width: Option<u32>,
    pub face_restore: bool,
    pub face_strength: u32,
    pub codec: String,
    /// None unless given: GIFs stay GIFs, everything else becomes MP4.
    pub container: Option<String>,
    pub quality: String,
    pub keep_audio: bool,
    pub fps_mult: u32,
    /// Seconds.
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub image_a: Option<String>,
    pub image_b: Option<String>,
    pub alpha: u32,
    pub search: Option<String>,
    pub models_dir: Option<String>,
    pub errors: Vec<String>,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            command: Command::Help,
            input: None,
            output: None,
            model: "upscayl-standard-4x".into(),
            models: Vec::new(),
            effort: None,
            scale: 4,
            format: "png".into(),
            compression: 0,
            tile: 0,
            gpu: String::new(),
            threads: None,
            tta: false,
            double: false,
            recursive: false,
            overwrite: false,
            width: None,
            face_restore: false,
            face_strength: 70,
            codec: "h264".into(),
            container: None,
            quality: "balanced".into(),
            keep_audio: true,
            fps_mult: 1,
            start: None,
            end: None,
            image_a: None,
            image_b: None,
            alpha: 50,
            search: None,
            models_dir: None,
            errors: Vec::new(),
        }
    }
}

/// Every option that must be followed by a value.
const VALUE_OPTIONS: [&str; 33] = [
    "-i",
    "--input",
    "-o",
    "--output",
    "-m",
    "--model",
    "--models",
    "--models-dir",
    "--effort",
    "-s",
    "--scale",
    "-f",
    "--format",
    "-c",
    "--compression",
    "-t",
    "--tile",
    "-g",
    "--gpu",
    "-j",
    "--threads",
    "--width",
    "--face-strength",
    "--codec",
    "--container",
    "--quality",
    "--fps-mult",
    "--start",
    "--end",
    "--a",
    "--b",
    "--alpha",
    "--search",
];

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_gpu(text: &str) -> bool {
    text.split(',').all(|id| id == "-1" || digits(id))
}

/// `load:proc[,proc...]:save`.
fn is_threads(text: &str) -> bool {
    let parts: Vec<&str> = text.split(':').collect();
    parts.len() == 3 && digits(parts[0]) && parts[1].split(',').all(digits) && digits(parts[2])
}

/// Seconds, "mm:ss" or "h:mm:ss".
fn time(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().try_fold(0.0, |total, part| {
        let part = part.trim();
        // "1:" counts the empty part as 0, as JavaScript does.
        let value = if part.is_empty() && parts.len() > 1 {
            0.0
        } else {
            part.parse::<f64>().ok()?
        };
        (value.is_finite() && value >= 0.0).then_some(total * 60.0 + value)
    })
}

impl Args {
    /// Effort only says how much "Auto" may do.
    fn check_effort(&mut self) {
        let auto = match self.command {
            Command::Image | Command::Batch | Command::Video => self.model == AUTO_ID,
            Command::Compare => self.models.iter().any(|model| model == AUTO_ID),
            _ => false,
        };
        if self.effort.is_some() && !auto {
            self.errors.push(format!(
                "--effort needs the model {AUTO_ID} (image, batch, compare or video)."
            ));
        }
    }

    /// A number in the range, else an error and None.
    fn number(&mut self, flag: &str, value: &str, min: f64, max: f64, whole: bool) -> Option<f64> {
        let number =
            value.trim().parse::<f64>().ok().filter(|n| {
                n.is_finite() && *n >= min && *n <= max && (!whole || n.fract() == 0.0)
            });
        if number.is_none() {
            let range = if max.is_infinite() {
                format!("of {min} or more")
            } else {
                format!("from {min} to {max}")
            };
            let kind = if whole { "whole " } else { "" };
            self.errors.push(format!(
                "Invalid value \"{value}\" for {flag}. Use a {kind}number {range}."
            ));
        }
        number
    }

    /// The value in lower case when it is one of `allowed`, else an error.
    fn choice(&mut self, value: &str, allowed: [&str; 3], error: String) -> Option<String> {
        let lower = value.to_lowercase();
        if allowed.contains(&lower.as_str()) {
            return Some(lower);
        }
        self.errors.push(error);
        None
    }

    fn set(&mut self, flag: &str, raw: &str, value: String) {
        match flag {
            "-i" | "--input" => self.input = Some(value),
            "-o" | "--output" => self.output = Some(value),
            "-m" | "--model" => self.model = value,
            "--models" => {
                self.models = value
                    .split(',')
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .collect();
                if self.models.is_empty() {
                    self.errors
                        .push("--models needs a list of model IDs.".into());
                }
            }
            "--models-dir" => self.models_dir = Some(value),
            "--effort" => match Effort::parse(&value.to_lowercase()) {
                Some(effort) => self.effort = Some(effort),
                None => {
                    let ids = Effort::ALL.map(Effort::id);
                    let levels = match ids.split_last() {
                        Some((last, others)) => format!("{} or {last}", others.join(", ")),
                        None => String::new(),
                    };
                    self.errors
                        .push(format!("Invalid effort \"{value}\". Use {levels}."));
                }
            },
            "-s" | "--scale" => match value.trim().parse::<f64>() {
                Ok(n) if n.fract() == 0.0 && (1.0..=16.0).contains(&n) => self.scale = n as u32,
                _ => self.errors.push(format!(
                    "Invalid scale \"{value}\". Use a whole number from 1 to 16."
                )),
            },
            "-f" | "--format" => {
                let error = format!("Invalid image format \"{value}\". Use png, jpg, or webp.");
                if let Some(format) = self.choice(&value, ["png", "jpg", "webp"], error) {
                    self.format = format;
                }
            }
            "-c" | "--compression" => {
                if let Some(n) = self.number(flag, &value, 0.0, 100.0, true) {
                    self.compression = n as u32;
                }
            }
            "-t" | "--tile" => {
                // upscayl-bin refuses tiles of 1 to 31 pixels.
                match self.number(flag, &value, 0.0, f64::INFINITY, true) {
                    Some(n) if n > 0.0 && n < 32.0 => self.errors.push(format!(
                        "Invalid tile size \"{value}\". Use 0 or 32 and more."
                    )),
                    Some(n) => self.tile = n as u32,
                    None => {}
                }
            }
            "-g" | "--gpu" => {
                if is_gpu(&value) {
                    self.gpu = value;
                } else {
                    self.errors.push(format!(
                        "Invalid GPU \"{value}\". Use an ID such as 0 or 0,1."
                    ));
                }
            }
            "-j" | "--threads" => {
                if is_threads(&value) {
                    self.threads = Some(value);
                } else {
                    self.errors.push(format!(
                        "Invalid threads \"{value}\". Use load:proc:save, such as 2:2:4."
                    ));
                }
            }
            "--width" => {
                if let Some(n) = self.number(flag, &value, 1.0, 100000.0, true) {
                    self.width = Some(n as u32);
                }
            }
            "--tta" => self.tta = true,
            "--double" => self.double = true,
            "-r" | "--recursive" => self.recursive = true,
            "--overwrite" => self.overwrite = true,
            "--face-restore" => self.face_restore = true,
            "--face-strength" => {
                if let Some(n) = self.number(flag, &value, 0.0, 100.0, false) {
                    self.face_strength = n.round() as u32;
                }
            }
            "--codec" => {
                let error = format!("Invalid video codec \"{value}\". Use h264, h265, or vp9.");
                if let Some(codec) = self.choice(&value, ["h264", "h265", "vp9"], error) {
                    self.codec = codec;
                }
            }
            "--container" => {
                let error = format!("Invalid video container \"{value}\". Use mp4, mkv, or webm.");
                if let Some(container) = self.choice(&value, ["mp4", "mkv", "webm"], error) {
                    self.container = Some(container);
                }
            }
            "--quality" => {
                let error = format!("Invalid quality \"{value}\". Use high, balanced, or compact.");
                if let Some(quality) = self.choice(&value, ["high", "balanced", "compact"], error) {
                    self.quality = quality;
                }
            }
            "--no-audio" => self.keep_audio = false,
            "--fps-mult" => match value.as_str() {
                "1" | "2" | "4" => self.fps_mult = value.parse().unwrap_or(1),
                _ => self.errors.push(format!(
                    "Invalid frame rate multiplier \"{value}\". Use 1, 2, or 4."
                )),
            },
            "--start" | "--end" => match time(&value) {
                Some(seconds) if flag == "--start" => self.start = Some(seconds),
                Some(seconds) => self.end = Some(seconds),
                None => {
                    let which = &flag[2..];
                    self.errors.push(format!(
                        "Invalid {which} time \"{value}\". Use seconds or mm:ss."
                    ));
                }
            },
            "--a" => self.image_a = Some(value),
            "--b" => self.image_b = Some(value),
            "--alpha" => {
                if let Some(n) = self.number(flag, &value, 0.0, 100.0, false) {
                    self.alpha = n.round() as u32;
                }
            }
            "--search" => self.search = Some(value),
            "--list" => {}
            _ => self.errors.push(format!("Unknown option \"{raw}\".")),
        }
    }
}

/// `--flag value`, `--flag=value` and the short forms. All errors are collected.
pub fn parse(argv: &[String]) -> Args {
    let args: Vec<&str> = argv
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--cli")
        .collect();
    let mut result = Args::default();
    let Some(&first) = args.first() else {
        return result;
    };
    let mut at = 0;
    if let Some(command) = Command::named(first) {
        result.command = command;
        at = 1;
    } else if !first.starts_with('-') {
        result.errors.push(format!(
            "Unknown command \"{first}\". Run --help for usage."
        ));
        return result;
    } else {
        // Only options: an image.
        result.command = Command::Image;
    }
    while at < args.len() {
        let raw = args[at];
        at += 1;
        match raw {
            "-h" | "--help" => {
                result.command = Command::Help;
                return result;
            }
            "-v" | "--version" => {
                result.command = Command::Version;
                return result;
            }
            _ => {}
        }
        let (flag, inline) = match raw.split_once('=') {
            Some((flag, value)) if raw.starts_with("--") => (flag, Some(value)),
            _ => (raw, None),
        };
        let mut value = String::new();
        if VALUE_OPTIONS.contains(&flag) {
            let found = inline.or_else(|| {
                // "-1" is a value (the CPU for --gpu), "-o" is the next option.
                let next = args.get(at).copied().filter(|next| {
                    !next.starts_with('-') || next[1..].starts_with(|c: char| c.is_ascii_digit())
                })?;
                at += 1;
                Some(next)
            });
            match found.filter(|v| !v.trim().is_empty()) {
                Some(found) => value = found.to_string(),
                None => {
                    result.errors.push(format!("{flag} needs a value."));
                    continue;
                }
            }
        }
        result.set(flag, raw, value);
    }
    result.check_effort();
    result
}

pub fn help(version: &str) -> String {
    format!("Upscayl-Next CLI v{version} (Orion)\n{HELP}")
}

const HELP: &str = "
Usage:
  upscayl-next <command> [options]

Commands:
  image     Upscale a single image
  batch     Upscale all images in a folder, or the pages of a CBZ file
  compare   Upscale a single image with multiple models in succession
  video     Upscale a video (with optional trim & AI FPS interpolation)
  blend     Blend two images together at a given ratio (0-100%)
  models    List bundled and installable catalog models

Common Options:
  -i, --input <path>        Input image, folder, or video file
  -o, --output <dir>        Output directory
  -m, --model <id>          Model ID (default: upscayl-standard-4x)
  --models <m1,m2,...>      Comma-separated models for 'compare'
  --models-dir <dir>        Custom models directory
  --effort <level>          low | medium | high | xhigh: how much orca-sr-auto-x2
                            may do, for pictures and videos (default: medium)
  -s, --scale <1-16>        Output scale factor (default: 4)
  --width <px>              Custom output width in pixels
  -f, --format <ext>        png | jpg | webp (default: png)
  -c, --compression <0-100> Compression level (default: 0)
  -t, --tile <px>           Tile size (0 = auto)
  -g, --gpu <id>            GPU ID (e.g. 0, 1, or 0,1)
  -j, --threads <l:p:s>     Thread split (e.g. 2:2:4)
  --double                  Run two passes (double upscale)
  -r, --recursive           Include subfolders, keeping their structure (batch)
  --tta                     Enable TTA mode
  --overwrite               Overwrite existing outputs
  --face-restore            Apply GFPGAN face restoration after upscaling
  --face-strength <0-100>   Face restoration strength (default: 70)

Video Options:
  --codec <h264|h265|vp9>   Video codec (default: h264)
  --container <mp4|mkv|webm> Output container (default: mp4, animated GIFs stay GIF)
  --quality <high|balanced|compact> Quality preset (default: balanced)
  --fps-mult <1|2|4>        AI frame interpolation multiplier (default: 1)
  --start <time>            Trim start (seconds or mm:ss)
  --end <time>              Trim end (seconds or mm:ss)
  --no-audio                Drop audio track

Blend Options:
  --a <file>                First image (0%)
  --b <file>                Second image (100%)
  --alpha <0-100>           Weight of Image B (default: 50)

Examples:
  upscayl-next batch -i ./photos -o ./out --recursive
  upscayl-next image -i photo.jpg -o ./out -m high-fidelity-4x -s 4 -f webp
  upscayl-next compare -i art.png -o ./out --models upscayl-standard-4x,digital-art-4x
  upscayl-next blend --a photo.jpg --b upscaled.png -o ./out --alpha 75
  upscayl-next models --search anime
";

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Args {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn commands_and_flags_as_in_version_2() {
        let image = of(&[
            "image",
            "-i",
            "photo.jpg",
            "-o",
            "./out",
            "-f",
            "WEBP",
            "-c",
            "15",
            "--double",
            "--face-restore",
            "--face-strength=80",
        ]);
        assert!(image.errors.is_empty(), "{:?}", image.errors);
        assert_eq!(image.command, Command::Image);
        assert_eq!((image.format.as_str(), image.compression), ("webp", 15));
        assert!(image.double && image.face_restore);
        assert_eq!(image.face_strength, 80);
        let video = of(&[
            "video",
            "--fps-mult",
            "2",
            "--start",
            "0:05",
            "--end",
            "1:00:10",
        ]);
        assert_eq!(video.fps_mult, 2);
        assert_eq!((video.start, video.end), (Some(5.0), Some(3610.0)));
        assert_eq!(of(&["--cli", "-i", "a"]).command, Command::Image);
        assert_eq!(of(&[]).command, Command::Help);
        assert_eq!(of(&["batch", "-i", "a", "-v"]).command, Command::Version);
        assert_eq!(of(&["image", "-g", "-1"]).gpu, "-1");
        assert_eq!(
            of(&["upscale"]).errors,
            ["Unknown command \"upscale\". Run --help for usage."]
        );
        assert!(help("1.2.3").starts_with("Upscayl-Next CLI v1.2.3 (Orion)\n\nUsage:"));
    }

    #[test]
    fn effort_is_for_auto_only() {
        let auto = ["-m", "orca-sr-auto-x2"];
        let low = of(&["image", auto[0], auto[1], "--effort", "LOW"]);
        assert!(low.errors.is_empty(), "{:?}", low.errors);
        assert_eq!(low.effort, Some(Effort::Low));
        // The order of the options does not matter.
        let medium = of(&["batch", "--effort=medium", auto[0], auto[1]]);
        assert!(medium.errors.is_empty(), "{:?}", medium.errors);
        assert_eq!(medium.effort, Some(Effort::Medium));
        assert_eq!(of(&["image"]).effort, None);
        for effort in Effort::ALL {
            for command in ["image", "batch", "video"] {
                let args = of(&[command, auto[0], auto[1], "--effort", effort.id()]);
                assert!(args.errors.is_empty(), "{:?}", args.errors);
                assert_eq!(args.effort, Some(effort));
            }
        }
        let compare = of(&[
            "compare",
            "--models",
            "remacri-4x,orca-sr-auto-x2",
            "--effort",
            "low",
        ]);
        assert!(compare.errors.is_empty(), "{:?}", compare.errors);
        assert_eq!(
            of(&["image", auto[0], auto[1], "--effort", "max"]).errors,
            ["Invalid effort \"max\". Use low, medium, high or xhigh."]
        );
        for args in [
            vec!["image", "--effort", "low"],
            vec!["image", "-m", "remacri-4x", "--effort", "medium"],
            vec!["video", "--effort", "high"],
            vec!["blend", "--effort", "low"],
            vec!["compare", auto[0], auto[1], "--effort", "low"],
        ] {
            assert_eq!(
                of(&args).errors,
                ["--effort needs the model orca-sr-auto-x2 (image, batch, compare or video)."],
                "{args:?}"
            );
        }
        assert_eq!(
            of(&["image", "--effort"]).errors,
            ["--effort needs a value."]
        );
    }

    #[test]
    fn missing_and_out_of_range_values_are_errors() {
        let errors = |args: &[&str]| {
            let mut all = vec!["image"];
            all.extend(args);
            of(&all).errors.len()
        };
        for flag in [
            "-i",
            "-m",
            "--models-dir",
            "-j",
            "-g",
            "--width",
            "--search",
            "--a",
        ] {
            assert_eq!(errors(&[flag]), 1, "{flag}");
            assert_eq!(errors(&[flag, "--tta"]), 1, "{flag}");
        }
        assert_eq!(errors(&["--model="]), 1);
        for args in [
            ["-c", "101"],
            ["-c", "x"],
            ["-t", "8"],
            ["--alpha", "-5"],
            ["--face-strength", "200"],
            ["--width", "1.5"],
            ["-j", "fast"],
            ["--quality", "best"],
            ["--fps-mult", "3"],
            ["--start", "abc"],
        ] {
            assert_eq!(errors(&args), 1, "{args:?}");
        }
        assert_eq!(errors(&["-f", "bmp", "--unknown-flag"]), 2);
        assert_eq!(
            of(&["image", "-c", "x"]).errors,
            ["Invalid value \"x\" for -c. Use a whole number from 0 to 100."]
        );
        assert_eq!(
            of(&["image", "-t", "-1"]).errors,
            ["Invalid value \"-1\" for -t. Use a whole number of 0 or more."]
        );
    }
}
