//! What the page asks about the content of a file, and which members of the
//! model family there are.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use image::{DynamicImage, ImageDecoder, ImageReader};
use serde::Serialize;
use serde_json::{json, Value};

use super::{look, Shares};
use crate::dispatch::{self, Handler};
use crate::effort::{self, Effort};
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
    /// The models that will run.
    models: Vec<String>,
    /// "clear" or "mixed".
    reason: &'static str,
    shares: [f32; 3],
}

fn analysis(shares: Shares, video: bool, effort: Effort) -> Analysis {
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
            effort::picture_model(effort, family::AUTO_ID, &shares)
        },
        reason: if confidence >= 0.65 { "clear" } else { "mixed" },
        models: models(shares, video, effort),
        shares: [shares.real, shares.anime, shares.text],
    }
}

/// The ids that "Auto" runs for this content.
fn models(shares: Shares, video: bool, effort: Effort) -> Vec<String> {
    if !video {
        let recipe = effort::picture_recipe(effort, family::AUTO_ID, &shares);
        return recipe.parts.into_iter().map(|part| part.model).collect();
    }
    let mut ids = vec![family::CORE_ID.to_string()];
    let plan = effort::video_plan(effort, family::AUTO_ID);
    if plan.anime > 0 && shares.anime >= effort::DRAWN_SCENE {
        ids.push(effort::ANIME_VIDEO_ID.to_string());
    }
    ids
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
    // A GIF is upscaled as with medium effort.
    let gif = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let effort = payload["effort"].as_str().and_then(Effort::parse);
    let effort = effort.filter(|_| !gif).unwrap_or_default();
    let shares = shares.map_err(|e| e.to_string())?;
    dispatch::answer(analysis(shares, video, effort))
}

/// The bundled model that "Auto" takes for a picture, or for the pictures of a
/// folder.
pub fn picture_model(path: &Path, effort: Effort) -> Result<String> {
    // Low takes the same model for everything, and the levels above medium look
    // at each picture when it is upscaled: nothing to look at here, and a file
    // that cannot be read changes nothing.
    let shares = if effort != Effort::Medium {
        Ok(Shares {
            real: 0.0,
            anime: 0.0,
            text: 0.0,
        })
    } else if path.is_dir() {
        folder(path)
    } else {
        picture(path)
    }?;
    Ok(effort::picture_model(effort, family::AUTO_ID, &shares))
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
    fn the_suggested_model_follows_the_effort() {
        let folder = TempFolder::new("analyze-effort");
        let (app, _host) = testing::app(folder.path());
        let file = folder.path().join("noise.png");
        testing_noise().save(&file).unwrap();
        let suggested = |effort: Value| {
            let payload = json!({"path": file, "effort": effort});
            let answer = app.invoke(channels::ANALYZE_MEDIA, payload).unwrap();
            answer["suggestedModel"].as_str().unwrap().to_string()
        };
        let medium = app
            .invoke(channels::ANALYZE_MEDIA, json!({"path": file}))
            .unwrap()["suggestedModel"]
            .clone();
        assert_ne!(medium, "upscayl-lite-4x");
        assert_eq!(suggested(json!("low")), "upscayl-lite-4x");
        for same in [json!("medium"), json!("max"), json!(3), Value::Null] {
            assert_eq!(medium, suggested(same.clone()), "{same}");
        }
        assert_eq!(
            picture_model(&file, Effort::Low).unwrap(),
            "upscayl-lite-4x"
        );
        assert_eq!(medium, picture_model(&file, Effort::Medium).unwrap());
        // Above medium "Auto" stays and the models are named.
        let models = |effort: &str| {
            let payload = json!({"path": file, "effort": effort});
            app.invoke(channels::ANALYZE_MEDIA, payload).unwrap()["models"].clone()
        };
        for effort in ["high", "xhigh"] {
            assert_eq!(suggested(json!(effort)), family::AUTO_ID);
        }
        assert_eq!(models("medium"), json!([medium]));
        assert_eq!(models("high"), json!(["upscayl-standard-4x"]));
        assert_eq!(models("low"), json!(["upscayl-lite-4x"]));
    }

    #[test]
    fn videos_name_the_drawing_model_only_for_drawings() {
        let shares = |anime| Shares {
            real: 1.0 - anime,
            anime,
            text: 0.0,
        };
        let core = "orca-sr-core-x2";
        let drawn = models(shares(0.8), true, Effort::High);
        assert_eq!(drawn, [core, effort::ANIME_VIDEO_ID]);
        assert_eq!(models(shares(0.8), true, Effort::Medium), [core]);
        assert_eq!(models(shares(0.3), true, Effort::XHigh), [core]);
    }

    /// Grain, which medium effort does not give to the light model. The same as
    /// in the test of the command line.
    fn testing_noise() -> image::RgbaImage {
        let mut seed = 1u32;
        image::RgbaImage::from_fn(96, 96, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (seed >> 16) as u8;
            image::Rgba([v, v / 2 + 60, v / 3 + 40, 255])
        })
    }

    #[test]
    fn kinds_and_models_follow_the_shares() {
        let shares = |real, anime, text| Shares { real, anime, text };
        let drawn = analysis(shares(0.1, 0.9, 0.0), false, Effort::Medium);
        assert_eq!((drawn.kind, drawn.reason), ("anime", "clear"));
        assert_eq!(drawn.suggested_model, "digital-art-4x");
        let unsure = analysis(shares(0.55, 0.45, 0.0), true, Effort::Low);
        assert_eq!((unsure.kind, unsure.reason), ("photo", "mixed"));
        assert_eq!(unsure.suggested_model, family::AUTO_ID);
    }
}
