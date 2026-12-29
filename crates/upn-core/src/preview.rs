//! The live preview: only the visible part of a picture goes through the model,
//! with enough of its surroundings that it looks as it will in the result.
//!
//! The latest request wins. An older one is stopped at once and answers null.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dispatch::{self, Handler};
use crate::effort::{self, Effort, Recipe};
use crate::jobs::{lock, JobContext, JobKind};
use crate::models::{self, Runtime};
use crate::output::TempDir;
use crate::pixels::bleed_transparent_pixels;
use crate::types::ImageFormat;
use crate::upscale::{Options, Size};
use crate::{channels, content, family, mix, App, Error, Pixels, Result};

/// Input pixels around the part that only serve as context. The engine gives
/// its tiles at most this much.
const CONTEXT: u32 = 32;
/// Crops start on this grid, so that they line up with what the model sees of
/// the whole picture.
const GRID: u32 = 32;
/// The longest side of a part, in input pixels.
const MAX_SIDE: u32 = 640;
/// With two passes the second one works on a picture that is larger already.
const MAX_SIDE_DOUBLE: u32 = 256;
/// More than any photo, as for the jobs.
const MAX_PIXELS: u64 = 1 << 29;
/// The page tells this error apart and explains it in its language.
pub const TOO_SLOW: &str = "PREVIEW_UNSUPPORTED";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Request {
    token: u64,
    image_path: String,
    /// In pixels of the picture as it is displayed.
    rect: Rect,
    model: String,
    /// For "Auto"; medium when it is missing or unknown.
    effort: Value,
    /// "" for the scale of the model.
    scale: Value,
    tile_size: Option<u32>,
    tta_mode: bool,
    gpu_id: Option<String>,
    save_image_as: String,
    double: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    token: u64,
    path: String,
    rect: Rect,
    /// The model that ran, which "Auto" leaves open; "Auto" for a mixture.
    model: String,
}

struct Source {
    key: (PathBuf, u64, Option<SystemTime>),
    pixels: Arc<Pixels>,
    /// With the colours of invisible pixels taken from their neighbours.
    bled: Option<Arc<Pixels>>,
    icc: Option<Vec<u8>>,
    /// What "Auto" sees in the picture, looked at when first needed.
    shares: OnceLock<content::Shares>,
}

#[derive(Default)]
struct Previews {
    latest: Mutex<u64>,
    /// The picture of the last request, so that moving the view does not read
    /// the file again.
    source: Mutex<Option<Arc<Source>>>,
    /// The folder of the results and the files in it, the latest last.
    files: Mutex<Option<(TempDir, Vec<PathBuf>)>>,
}

/// The part to compute, with its size limited around its middle.
fn limit(rect: Rect, width: u32, height: u32, side: u32) -> Rect {
    let fit = |start: u32, length: u32, size: u32| {
        let start = start.min(size.saturating_sub(1));
        let length = length.clamp(1, size - start);
        let kept = length.min(side);
        (start + (length - kept) / 2, kept)
    };
    let (x, w) = fit(rect.x, rect.width, width);
    let (y, h) = fit(rect.y, rect.height, height);
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// The part with its context, on the grid where the picture does not end.
fn with_context(part: Rect, width: u32, height: u32) -> Rect {
    let side = |start: u32, length: u32, size: u32| {
        let from = start.saturating_sub(CONTEXT) / GRID * GRID;
        let to = (start + length + CONTEXT).next_multiple_of(GRID).min(size);
        (from, to - from)
    };
    let (x, w) = side(part.x, part.width, width);
    let (y, h) = side(part.y, part.height, height);
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn crop(image: &Pixels, part: Rect) -> Result<Pixels> {
    let row = part.width as usize * 4;
    let mut rgba = Vec::with_capacity(row * part.height as usize);
    for y in part.y..part.y + part.height {
        let at = (y as usize * image.width as usize + part.x as usize) * 4;
        rgba.extend_from_slice(&image.rgba[at..at + row]);
    }
    Pixels::new(part.width, part.height, rgba)
}

/// The picture as the page shows it: turned as its EXIF says.
fn read(path: &Path) -> Result<(Pixels, Option<Vec<u8>>)> {
    let failed = |why: &dyn std::fmt::Display| {
        Error::Failed(format!(
            "Error: Couldn't read the image '{}'! {why}",
            path.display()
        ))
    };
    let mut reader = ImageReader::open(path)
        .map_err(|e| failed(&e))?
        .with_guessed_format()
        .map_err(|e| failed(&e))?;
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(|e| failed(&e))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(failed(&format!("It is too large ({width}x{height}).")));
    }
    // A CMYK profile does not describe the RGB pixels that come out.
    let icc = decoder
        .icc_profile()
        .ok()
        .flatten()
        .filter(|icc| matches!(icc.get(16..20), Some(b"RGB ")));
    let turn = decoder.orientation().map_err(|e| failed(&e))?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| failed(&e))?;
    image.apply_orientation(turn);
    let image = image.into_rgba8();
    Ok((
        Pixels::new(image.width(), image.height(), image.into_raw())?,
        icc,
    ))
}

fn source(previews: &Previews, path: &Path) -> Result<Arc<Source>> {
    let meta = std::fs::metadata(path).map_err(Error::from)?;
    let key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    let mut cached = lock(&previews.source);
    if let Some(source) = cached.as_ref().filter(|s| s.key == key) {
        return Ok(source.clone());
    }
    let (pixels, icc) = read(path)?;
    let bled = pixels.has_alpha().then(|| {
        let mut bled = pixels.clone();
        bleed_transparent_pixels(&mut bled.rgba, bled.width, bled.height);
        Arc::new(bled)
    });
    let source = Arc::new(Source {
        key,
        pixels: Arc::new(pixels),
        bled,
        icc,
        shares: OnceLock::new(),
    });
    *cached = Some(source.clone());
    Ok(source)
}

/// What runs for this request, refused when it would take too long.
fn recipe(app: &App, id: &str, effort: Effort, source: &Source) -> Result<Recipe> {
    let recipe = if id == family::AUTO_ID {
        let p = &source.pixels;
        let shares = source
            .shares
            .get_or_init(|| content::look(&p.rgba, p.width, p.height));
        effort::picture_recipe(effort, id, shares)
    } else {
        Recipe::single(id)
    };
    for part in &recipe.parts {
        let custom = app.store.custom_models_path();
        let spec = models::locate(&part.model, custom.as_deref(), &app.paths)?;
        // Python and upscayl-bin start for seconds each time.
        if spec.runtime != Runtime::Ncnn {
            return Err(Error::failed(TOO_SLOW));
        }
        if let Err(error) = spec.graph_scale() {
            return Err(match error {
                Error::Unsupported(_) => Error::failed(TOO_SLOW),
                other => other,
            });
        }
    }
    Ok(recipe)
}

fn render(app: &App, job: &Arc<JobContext>, request: &Request) -> Result<Answer> {
    let previews = app.state::<Previews>();
    let source = source(&previews, Path::new(&request.image_path))?;
    job.check()?;
    let effort = request.effort.as_str().and_then(Effort::parse);
    let recipe = recipe(app, &request.model, effort.unwrap_or_default(), &source)?;
    let custom = app.store.custom_models_path();
    let (width, height) = (source.pixels.width, source.pixels.height);
    let side = if request.double {
        MAX_SIDE_DOUBLE
    } else {
        MAX_SIDE
    };
    let part = limit(request.rect, width, height, side);
    let around = with_context(part, width, height);
    let scale = match &request.scale {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    let scale = scale.map(|n| n.clamp(1, 16) as u32);
    let transparent = ImageFormat::parse(&request.save_image_as).keeps_transparency();
    let input = match &source.bled {
        Some(bled) if transparent => bled,
        _ => &source.pixels,
    };
    let mut result = crop(input, around)?;
    let passes = if request.double { 2 } else { 1 };
    for pass in 1..=passes {
        let options = Options {
            // A mixture is restored at the size of the result, as a job does.
            size: match scale {
                Some(scale) if mix::plain(&recipe).is_none() => Size::Scale(scale),
                _ => Size::Native,
            },
            tile: request.tile_size.unwrap_or(0),
            tta: request.tta_mode && pass == passes,
            gpu: request.gpu_id.clone().unwrap_or_default(),
            // The alpha is copied below from the pixels before bleeding.
            keep_alpha: false,
        };
        let before = result;
        let from = (before.width, before.height);
        let mut next = mix::picture(
            app,
            job,
            &before,
            &recipe,
            custom.as_deref(),
            &options,
            &mut |_| {},
        )?;
        if transparent && source.bled.is_some() {
            let alpha = if pass == 1 {
                crop(&source.pixels, around)?
            } else {
                before
            };
            alpha.copy_alpha_to(&mut next)?;
        }
        // As a job does: each pass ends at the requested size.
        result = match scale {
            Some(scale) => next.resize(from.0 * scale, from.1 * scale)?,
            None => next,
        };
        job.check()?;
    }
    let factor = result.width / around.width;
    let shown = crop(
        &result,
        Rect {
            x: (part.x - around.x) * factor,
            y: (part.y - around.y) * factor,
            width: part.width * factor,
            height: part.height * factor,
        },
    )?;
    job.check()?;
    let path = write(app, &previews, request.token, &shown, source.icc.clone())?;
    app.allow_file(&path);
    Ok(Answer {
        token: request.token,
        path: path.to_string_lossy().into_owned(),
        rect: part,
        model: match recipe.parts.as_slice() {
            [part] => part.model.clone(),
            _ => request.model.clone(),
        },
    })
}

fn write(
    app: &App,
    previews: &Previews,
    token: u64,
    pixels: &Pixels,
    icc: Option<Vec<u8>>,
) -> Result<PathBuf> {
    let mut files = lock(&previews.files);
    if files.is_none() {
        let folder = app.temp.create(&app.paths.temp, "upscayl-preview-")?;
        *files = Some((folder, Vec::new()));
    }
    let Some((folder, written)) = files.as_mut() else {
        return Err(Error::failed("No folder for the preview."));
    };
    let path = folder.path().join(format!("preview-{token}.png"));
    let failed = |e: &dyn std::fmt::Display| Error::Failed(format!("Could not write: {e}"));
    let file = BufWriter::new(File::create(&path)?);
    // Fast, not small: it lives for a moment.
    let mut encoder = PngEncoder::new_with_quality(file, CompressionType::Fast, FilterType::Sub);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc).map_err(|e| failed(&e))?;
    }
    encoder
        .write_image(
            &pixels.rgba,
            pixels.width,
            pixels.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| failed(&e))?;
    // The one before stays: the page shows it until this one has loaded.
    written.push(path.clone());
    while written.len() > 2 {
        let _ = std::fs::remove_file(written.remove(0));
    }
    Ok(path)
}

fn preview(app: &Arc<App>, payload: Value) -> std::result::Result<Value, String> {
    let request: Request = dispatch::parse(payload)?;
    let previews = app.state::<Previews>();
    let job = {
        // Held while stopping and starting, so that an older request cannot
        // stop a newer one.
        let mut latest = lock(&previews.latest);
        if request.token <= *latest {
            return Ok(Value::Null);
        }
        *latest = request.token;
        app.jobs.stop(JobKind::Preview);
        app.jobs.start(JobKind::Preview)
    };
    // An empty part only stops the work: the preview was closed.
    let result = if request.image_path.is_empty() {
        Err(Error::Stopped)
    } else {
        render(app, &job, &request)
    };
    app.jobs.finish(&job);
    match result {
        _ if job.stopped() => Ok(Value::Null),
        Ok(answer) => dispatch::answer(answer),
        Err(Error::Stopped) => Ok(Value::Null),
        Err(error) => Err(error.to_string()),
    }
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![(channels::PREVIEW_REGION, Handler::Invoke(preview))]
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
