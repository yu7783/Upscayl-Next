//! Mix two pictures of the same motif, for example two models.

use std::path::{Path, PathBuf};

use super::names::{blend_name, blend_percent};
use super::read::{read, Picture};
use super::write::{self, Save};
use crate::jobs::JobKind;
use crate::output::{resolve_output, resolve_path, ResolveOptions};
use crate::types::{BlendImagesPayload, BlendImagesResult, ImageFormat};
use crate::{App, Error, Result};

/// The app and the command line name and replace blends differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendRule {
    /// The same pair rewrites its file; another pair gets its own.
    App,
    /// An existing result is kept unless `overwrite` is set.
    Cli { overwrite: bool },
}

#[derive(Debug, Clone)]
pub struct BlendDone {
    pub result: BlendImagesResult,
    /// The result was already there (command line only).
    pub skipped: bool,
}

fn require_file(path: &Path, which: &str) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(Error::Failed(format!(
            "Image {which} not found: {}",
            path.display()
        )))
    }
}

/// `alphaPercent` 0 gives the first picture, 100 the second. The first is
/// resized to the size of the second.
pub fn blend(app: &App, request: &BlendImagesPayload, rule: BlendRule) -> Result<BlendDone> {
    let a = resolve_path(Path::new(&request.image_a_path));
    let b = resolve_path(Path::new(&request.image_b_path));
    let folder = resolve_path(Path::new(&request.output_dir));
    require_file(&a, "A")?;
    require_file(&b, "B")?;
    if request.output_dir.is_empty() || !folder.is_dir() {
        return Err(Error::Failed(format!(
            "Output folder not found: {}",
            folder.display()
        )));
    }
    let percent = blend_percent(request.alpha_percent);
    let format = ImageFormat::parse(&request.save_image_as);
    let stem = |p: &Path| {
        p.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let or = |text: &str, other: String| {
        if text.is_empty() {
            other
        } else {
            text.to_string()
        }
    };
    let (label_a, label_b) = match rule {
        BlendRule::App => (
            or(&request.label_a, "A".into()),
            or(&request.label_b, "B".into()),
        ),
        BlendRule::Cli { .. } => (
            or(&request.label_a, stem(&a)),
            or(&request.label_b, stem(&b)),
        ),
    };
    let base: PathBuf = folder.join(blend_name(
        &or(&request.base_name, stem(&b)),
        &label_a,
        &label_b,
        percent,
        format,
    ));

    let Picture {
        pixels: mut second,
        meta: second_meta,
    } = read(&b)?;
    let first = read(&a)?.pixels.resize(second.width, second.height)?;
    let t = f64::from(percent) / 100.0;
    for (to, &from) in second.rgba.iter_mut().zip(&first.rgba) {
        *to = (f64::from(from) * (1.0 - t) + f64::from(*to) * t + 0.5) as u8;
    }

    let (overwrite, options) = match rule {
        BlendRule::App => (
            false,
            ResolveOptions {
                reuse_unrecorded: false,
                ..ResolveOptions::default()
            },
        ),
        BlendRule::Cli { overwrite } => (overwrite, ResolveOptions::default()),
    };
    let output = resolve_output(&app.paths.data, &base, &[&a, &b], overwrite, options);
    let result = BlendImagesResult {
        output_path: output.file.to_string_lossy().into_owned(),
        width: second.width,
        height: second.height,
        alpha_percent: percent,
    };
    if matches!(rule, BlendRule::Cli { .. }) && output.reuse {
        return Ok(BlendDone {
            result,
            skipped: true,
        });
    }

    let compression = request.compression.min(99);
    if format == ImageFormat::Jpg {
        // Flattened on black.
        for pixel in second.rgba.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    // Everything of the named source, or how to show the second picture.
    let copied = request
        .source_metadata_path
        .as_deref()
        .filter(|_| request.copy_metadata);
    let meta = match copied {
        Some(source) => match read(&resolve_path(Path::new(source))) {
            Ok(source) => {
                let mut meta = source.meta.kept(true);
                meta.icc = second_meta.icc.clone();
                meta
            }
            Err(error) => {
                app.log(&format!(
                    "⚠️ Could not copy metadata to blended image: {error}"
                ));
                second_meta.kept(false)
            }
        },
        None => second_meta.kept(false),
    };
    let save = Save {
        format,
        // Lossy WebP even at 0, as before.
        compression: if format == ImageFormat::Webp {
            compression.max(1)
        } else {
            compression
        },
        png_level: Some(((request.compression.min(100) * 9 + 50) / 100) as u8),
        meta,
        face: None,
        face_required: false,
    };
    // Not stopped by the Stop button: the page waits for the answer.
    let job = app.jobs.start(JobKind::Preview);
    let saved = write::save(app, &job, &second, &output.file, &save);
    app.jobs.finish(&job);
    if let Some(error) = saved?.metadata_error {
        app.log(&format!(
            "⚠️ Could not copy metadata to blended image: {error}"
        ));
    }
    if let Err(error) = output.record() {
        app.log(&format!("Could not record the result: {error}"));
    }
    Ok(BlendDone {
        result,
        skipped: false,
    })
}
