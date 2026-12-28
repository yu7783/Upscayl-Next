//! Writing results: encoded, restored faces, metadata, all under a temporary
//! name that becomes the real one when it is complete.

use std::path::Path;
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};

use super::face::restore_face;
use super::meta::Metadata;
use crate::jobs::JobContext;
use crate::output::Staged;
use crate::types::ImageFormat;
use crate::{App, Error, Pixels, Result};

/// The largest side that WebP can hold.
const WEBP_SIDE: u32 = 16383;

#[derive(Debug, Clone)]
pub(crate) struct Save {
    pub format: ImageFormat,
    /// The setting of the page, 0 to 100: JPG and WebP quality is 100 minus it,
    /// and WebP at 0 is lossless.
    pub compression: u32,
    /// Fast, or a zlib level from 0 to 9.
    pub png_level: Option<u8>,
    /// What to write into the file (`Metadata::kept`).
    pub meta: Metadata,
    /// Restore faces with this strength.
    pub face: Option<u32>,
    /// A failed face restoration fails the picture instead of being a warning.
    pub face_required: bool,
}

/// What did not work but did not lose the picture.
#[derive(Debug, Default)]
pub(crate) struct Saved {
    pub face_warning: Option<String>,
    pub metadata_error: Option<String>,
}

pub(crate) fn quality(compression: u32) -> u8 {
    100u32.saturating_sub(compression).max(1) as u8
}

/// The picture as a file of the format, without metadata. JPG drops the alpha
/// channel; PNG and WebP keep it only where something is transparent.
pub(crate) fn encode(pixels: &Pixels, save: &Save) -> Result<Vec<u8>> {
    let failed = |e: &dyn std::fmt::Display| Error::Failed(format!("Could not encode: {e}"));
    let (width, height) = (pixels.width, pixels.height);
    let alpha = save.format.keeps_transparency() && pixels.has_alpha();
    // A grey profile only fits grey data.
    let gray = save.meta.gray_profile() && save.format != ImageFormat::Webp;
    let data: Vec<u8>;
    let (bytes, color) = match (gray, alpha) {
        (false, true) => (&pixels.rgba[..], ExtendedColorType::Rgba8),
        (gray, alpha) => {
            let pixel = pixels.rgba.chunks_exact(4);
            data = match (gray, alpha) {
                (false, _) => pixel.flat_map(|p| [p[0], p[1], p[2]]).collect(),
                (true, false) => pixel.map(|p| p[1]).collect(),
                (true, true) => pixel.flat_map(|p| [p[1], p[3]]).collect(),
            };
            let color = match (gray, alpha) {
                (false, _) => ExtendedColorType::Rgb8,
                (true, false) => ExtendedColorType::L8,
                (true, true) => ExtendedColorType::La8,
            };
            (&data[..], color)
        }
    };
    let mut file = Vec::new();
    match save.format {
        ImageFormat::Png => {
            let level = save
                .png_level
                .map_or(CompressionType::Fast, CompressionType::Level);
            PngEncoder::new_with_quality(&mut file, level, FilterType::Adaptive)
                .write_image(bytes, width, height, color)
                .map_err(|e| failed(&e))?;
        }
        ImageFormat::Jpg => {
            JpegEncoder::new_with_quality(&mut file, quality(save.compression))
                .write_image(bytes, width, height, color)
                .map_err(|e| failed(&e))?;
        }
        ImageFormat::Webp => {
            if width > WEBP_SIDE || height > WEBP_SIDE {
                return Err(Error::Failed(format!(
                    "A WebP picture can be at most {WEBP_SIDE} pixels wide and high, \
                     not {width}x{height}. Choose PNG or JPG."
                )));
            }
            let layout = if alpha {
                webp::PixelLayout::Rgba
            } else {
                webp::PixelLayout::Rgb
            };
            let lossless = save.compression == 0;
            let quality = if lossless {
                75.0
            } else {
                f32::from(quality(save.compression))
            };
            let encoded = webp::Encoder::new(bytes, layout, width, height)
                .encode_simple(lossless, quality)
                .map_err(|e| failed(&format!("{e:?}")))?;
            file.extend_from_slice(&encoded);
        }
    }
    Ok(file)
}

/// Write `pixels` to `target`, which appears only when complete and not at all
/// for a stopped job.
pub(crate) fn save(
    app: &App,
    job: &Arc<JobContext>,
    pixels: &Pixels,
    target: &Path,
    save: &Save,
) -> Result<Saved> {
    let failed = |e: &dyn std::fmt::Display| {
        Error::Failed(format!(
            "Error: Could not write the image {}: {e}",
            target.display()
        ))
    };
    job.check()?;
    let mut saved = Saved::default();
    let mut meta = save.meta.clone();
    let mut bytes = encode(pixels, save)?;
    let staged = Staged::new(target);
    if let Some(strength) = save.face {
        std::fs::write(staged.path(), &bytes).map_err(|e| failed(&e))?;
        saved.face_warning = restore_face(app, job, staged.path(), strength);
        if let (true, Some(warning)) = (save.face_required, &saved.face_warning) {
            return Err(Error::Failed(warning.clone()));
        }
        bytes = std::fs::read(staged.path()).map_err(|e| failed(&e))?;
        // The restored file is in colour.
        if saved.face_warning.is_none() && meta.gray_profile() {
            meta.icc = None;
        }
    }
    let (bytes, lost) = meta.embed(bytes, save.format);
    saved.metadata_error = lost;
    std::fs::write(staged.path(), bytes).map_err(|e| failed(&e))?;
    job.check()?;
    staged.commit().map_err(|e| failed(&e))?;
    Ok(saved)
}
