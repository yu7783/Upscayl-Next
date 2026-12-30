//! What the page asks about the content of a file, and which members of the
//! model family there are.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use image::{DynamicImage, ImageDecoder, ImageReader};
use serde::Serialize;
use serde_json::{json, Map, Value};

use super::{look, Shares};
use crate::dispatch::{self, Handler};
use crate::effort::{Effort, Kind, Plan};
use crate::{channels, family, process, video, App, Error, Result};

const VIDEOS: [&str; 10] = [
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "wmv", "flv", "ts", "mpg",
];
/// Every this many frames one is looked at, five in all.
const VIDEO_STEP: u32 = 30;
const VIDEO_FRAMES: u32 = 5;
/// Pictures of a folder that stand for all of them.
const FOLDER_PICTURES: usize = 5;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Analysis {
    /// "photo", "anime" or "text".
    kind: &'static str,
    /// The share of that kind.
    confidence: f32,
    suggested_model: String,
    /// The models that "Auto" runs for a picture like this, by effort.
    plans: Map<String, Value>,
    /// "clear" or "mixed".
    reason: &'static str,
    shares: [f32; 3],
}

fn analysis(shares: Shares, video: bool) -> Analysis {
    let (kind, confidence) = [
        ("photo", shares.real),
        ("anime", shares.anime),
        ("text", shares.text),
    ]
    .into_iter()
    .fold(
        ("photo", 0.0),
        |best, next| {
            if next.1 > best.1 {
                next
            } else {
                best
            }
        },
    );
    Analysis {
        kind,
        confidence,
        // Videos get the mixture of the family, which follows each scene.
        suggested_model: if video {
            family::AUTO_ID.to_string()
        } else {
            Kind::of(&shares).model().to_string()
        },
        plans: Effort::ALL
            .into_iter()
            .map(|effort| {
                let kind = Kind::of(&shares);
                let models = Plan { effort, kind }.models();
                (effort.name().to_string(), json!(models))
            })
            .collect(),
        reason: if confidence >= 0.65 { "clear" } else { "mixed" },
        shares: [shares.real, shares.anime, shares.text],
    }
}

fn picture(path: &Path) -> Result<Shares> {
    let failed =
        |why: &dyn std::fmt::Display| Error::Failed(format!("Could not read the picture: {why}"));
    let mut reader = ImageReader::open(path)
        .map_err(|e| failed(&e))?
        .with_guessed_format()
        .map_err(|e| failed(&e))?;
    reader.limits(image::Limits::no_limits());
    let decoder = reader.into_decoder().map_err(|e| failed(&e))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 1 << 29 {
        return Err(failed(&"it is too large"));
    }
    let image = DynamicImage::from_decoder(decoder)
        .map_err(|e| failed(&e))?
        .into_rgba8();
    Ok(look(image.as_raw(), image.width(), image.height()))
}

/// The mean over several pictures.
fn mean(all: &[Shares]) -> Option<Shares> {
    let count = all.len() as f32;
    (!all.is_empty()).then(|| Shares {
        real: all.iter().map(|s| s.real).sum::<f32>() / count,
        anime: all.iter().map(|s| s.anime).sum::<f32>() / count,
        text: all.iter().map(|s| s.text).sum::<f32>() / count,
    })
}

fn first_frames(app: &App, path: &Path) -> Result<Shares> {
    let ffmpeg =
        video::find_ffmpeg(app, "ffmpeg").ok_or_else(|| Error::failed("FFmpeg was not found."))?;
    let folder = app.temp.create(&app.paths.temp, "upscayl-look-")?;
    let select = format!("select=not(mod(n\\,{VIDEO_STEP})),scale='min(1280,iw)':-2");
    let mut command = process::command(&ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-vf", &select, "-fps_mode", "vfr"])
        .args(["-frames:v", &VIDEO_FRAMES.to_string()])
        .arg(folder.path().join("frame%d.png"));
    process::run(command, Duration::from_secs(20), None)?;
    let frames: Vec<Shares> = (1..=VIDEO_FRAMES)
        .filter_map(|n| picture(&folder.path().join(format!("frame{n}.png"))).ok())
        .collect();
    mean(&frames).ok_or_else(|| Error::failed("No picture could be read from the video."))
}

fn folder(path: &Path) -> Result<Shares> {
    let mut files: Vec<_> = std::fs::read_dir(path)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| file.is_file())
        .collect();
    files.sort();
    let found: Vec<Shares> = files
        .iter()
        .filter_map(|file| picture(file).ok())
        .take(FOLDER_PICTURES)
        .collect();
    mean(&found).ok_or_else(|| Error::failed("The folder has no pictures."))
}

fn analyze(app: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    let path = Path::new(payload["path"].as_str().unwrap_or_default());
    if !path.is_absolute() {
        return Err("No file to look at.".into());
    }
    let video = path.extension().is_some_and(|e| {
        let e = e.to_string_lossy().to_ascii_lowercase();
        VIDEOS.contains(&e.as_str()) || e == "gif"
    });
    let shares = if video {
        first_frames(app, path)
    } else if path.is_dir() {
        folder(path)
    } else {
        picture(path)
    };
    dispatch::answer(analysis(shares.map_err(|e| e.to_string())?, video))
}

/// What "Auto" does with a picture, or with the pictures of a folder.
pub fn picture_plan(path: &Path, effort: Effort) -> Result<Plan> {
    let shares = if path.is_dir() {
        folder(path)
    } else {
        picture(path)
    }?;
    let kind = Kind::of(&shares);
    Ok(Plan { effort, kind })
}

/// The models of "Orca SR" that can be chosen: a member only when its files
/// are there.
fn orca(app: &Arc<App>, _: Value) -> std::result::Result<Value, String> {
    let members = family::available(&app.paths);
    let core = members.dir.join(format!("{}.param", members.core));
    let there = core.is_file();
    Ok(json!({
        "auto": there.then_some(family::AUTO_ID),
        "core": there.then_some(members.core),
        "real": members.real,
        "anime": members.anime,
    }))
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (channels::ANALYZE_MEDIA, Handler::Invoke(analyze)),
        (channels::ORCA_FAMILY, Handler::Invoke(orca)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, TempFolder};

    #[test]
    fn a_picture_is_named_and_a_model_suggested() {
        let folder = TempFolder::new("analyze");
        let (app, _host) = testing::app(folder.path());
        let file = folder.path().join("flat.png");
        image::RgbaImage::from_fn(96, 96, |x, _| {
            image::Rgba(if x < 48 {
                [240, 240, 240, 255]
            } else {
                [20, 20, 20, 255]
            })
        })
        .save(&file)
        .unwrap();
        let answer = app
            .invoke(channels::ANALYZE_MEDIA, json!({"path": file}))
            .unwrap();
        assert!(answer["suggestedModel"].is_string() && answer["confidence"].is_number());
        assert!(app
            .invoke(channels::ANALYZE_MEDIA, json!({"path": "relative.png"}))
            .is_err());

        let family = app.invoke(channels::ORCA_FAMILY, Value::Null).unwrap();
        assert_eq!(family["core"], json!("orca-sr-core-x2"));
        assert_eq!(family["auto"], json!("orca-sr-auto-x2"));
    }

    #[test]
    fn kinds_and_models_follow_the_shares() {
        let shares = |real, anime, text| Shares { real, anime, text };
        let drawn = analysis(shares(0.1, 0.9, 0.0), false);
        assert_eq!((drawn.kind, drawn.reason), ("anime", "clear"));
        assert_eq!(drawn.suggested_model, "digital-art-4x");
        assert_eq!(
            Value::Object(drawn.plans),
            json!({
                "low": ["orca-sr-core-x2"],
                "medium": ["digital-art-4x"],
                "high": ["digital-art-4x", "orca-sr-core-x2"],
                "xhigh": ["digital-art-4x", "realesr-animevideov3-x4", "orca-sr-core-x2"],
            })
        );
        let unsure = analysis(shares(0.55, 0.45, 0.0), true);
        assert_eq!((unsure.kind, unsure.reason), ("photo", "mixed"));
        assert_eq!(unsure.suggested_model, family::AUTO_ID);
    }
}
