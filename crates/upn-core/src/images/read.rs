//! Reading pictures: the pixels as 8-bit RGBA, as they are stored (never
//! turned), and what the file carries besides them.

use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader};

use super::meta::Metadata;
use crate::{Error, Pixels, Result};

/// More than any photo; a damaged header must not ask for all the memory.
const MAX_PIXELS: u64 = 1 << 29;

#[derive(Debug)]
pub(crate) struct Picture {
    pub pixels: Pixels,
    pub meta: Metadata,
}

/// The first frame of a PNG, JPEG, WebP or BMP, whatever its name says. 16-bit,
/// grey, palette and CMYK pictures become 8-bit RGBA.
pub(crate) fn read(path: &Path) -> Result<Picture> {
    let failed = |why: &dyn std::fmt::Display| {
        Error::Failed(format!(
            "Error: Couldn't read the image '{}'! {why}",
            path.display()
        ))
    };
    let bytes = std::fs::read(path).map_err(|e| failed(&e))?;
    let mut reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| failed(&e))?;
    // The default limit refuses big photos.
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(|e| failed(&e))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(failed(&format!("It is too large ({width}x{height}).")));
    }
    let profile = decoder.icc_profile().ok().flatten();
    let color = decoder.color_type().has_color();
    let image = DynamicImage::from_decoder(decoder).map_err(|e| failed(&e))?;
    let image = image.into_rgba8();
    let mut meta = Metadata::read(&bytes);
    // A CMYK profile does not describe the RGB pixels that came out.
    meta.icc = profile.filter(|icc| match icc.get(16..20) {
        Some(b"RGB ") => true,
        Some(b"GRAY") => !color,
        _ => false,
    });
    let pixels = Pixels::new(image.width(), image.height(), image.into_raw())?;
    Ok(Picture { pixels, meta })
}
