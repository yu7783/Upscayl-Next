//! Pictures in memory: 8-bit RGBA, tightly packed rows.

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A buffer of this many bytes, or an error instead of an abort when the memory
/// is not there.
pub(crate) fn buffer(width: u32, height: u32, channels: u32) -> Result<Vec<u8>> {
    let bytes = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(u64::from(channels));
    let too_large = || Error::Failed(format!("The picture is too large ({width}x{height})."));
    let bytes = usize::try_from(bytes).map_err(|_| too_large())?;
    let mut data = Vec::new();
    data.try_reserve_exact(bytes).map_err(|_| too_large())?;
    data.resize(bytes, 0);
    Ok(data)
}

fn convolve(
    data: &[u8],
    from: (u32, u32),
    to: (u32, u32),
    kind: PixelType,
    filter: FilterType,
) -> Result<Vec<u8>> {
    let failed = |e: &dyn std::fmt::Display| Error::Failed(format!("Could not resize: {e}"));
    let source = ImageRef::new(from.0, from.1, data, kind).map_err(|e| failed(&e))?;
    let target = buffer(to.0, to.1, kind.size() as u32)?;
    let mut target = Image::from_vec_u8(to.0, to.1, target, kind).map_err(|e| failed(&e))?;
    // Colour and transparency are treated separately, as everywhere else.
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(filter))
        .use_alpha(false);
    Resizer::new()
        .resize(&source, &mut target, &options)
        .map_err(|e| failed(&e))?;
    Ok(target.into_vec())
}

/// Which of the 8 flips and rotations of test-time augmentation: bit 0 mirrors
/// left to right, bit 1 top to bottom, bit 2 then swaps x and y.
pub const TRANSFORMS: u8 = 8;

/// Write `from` (RGBA, `width` x `height`) to `into` as transform `t` turns it,
/// or with `back` undo it (`width` and `height` are then those of `from`).
pub(crate) fn turn(from: &[u8], width: u32, height: u32, t: u8, back: bool, into: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let swap = t & 4 != 0;
    let (out_w, out_h) = if swap { (h, w) } else { (w, h) };
    for y in 0..out_h {
        for x in 0..out_w {
            // The place of this pixel in `from`.
            let (mut sx, mut sy) = if swap { (y, x) } else { (x, y) };
            // Forward: mirror in the source. Back: the mirrors act on the
            // result, which after swapping has the other axes.
            let (flip_x, flip_y) = match (back, swap) {
                (true, true) => (t & 2 != 0, t & 1 != 0),
                _ => (t & 1 != 0, t & 2 != 0),
            };
            if flip_x {
                sx = w - 1 - sx;
            }
            if flip_y {
                sy = h - 1 - sy;
            }
            let (to, at) = ((y * out_w + x) * 4, (sy * w + sx) * 4);
            into[to..to + 4].copy_from_slice(&from[at..at + 4]);
        }
    }
}

impl Pixels {
    /// Fails when `rgba` does not have exactly the bytes of the size.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Pixels> {
        let bytes = u64::from(width) * u64::from(height) * 4;
        if bytes == 0 || rgba.len() as u64 != bytes {
            return Err(Error::Failed(format!(
                "Not a picture of {width}x{height} pixels."
            )));
        }
        Ok(Pixels {
            width,
            height,
            rgba,
        })
    }

    pub fn has_alpha(&self) -> bool {
        self.rgba.chunks_exact(4).any(|p| p[3] != 255)
    }

    /// Lanczos3 to another size, each channel on its own.
    pub fn resize(&self, width: u32, height: u32) -> Result<Pixels> {
        if (width, height) == (self.width, self.height) {
            return Ok(self.clone());
        }
        let data = convolve(
            &self.rgba,
            (self.width, self.height),
            (width, height),
            PixelType::U8x4,
            FilterType::Lanczos3,
        )?;
        Pixels::new(width, height, data)
    }

    /// The alpha channel of `self`, resized (bicubic) to the size of `target`
    /// and written into its alpha channel.
    pub(crate) fn copy_alpha_to(&self, target: &mut Pixels) -> Result<()> {
        let alpha: Vec<u8> = self.rgba.chunks_exact(4).map(|p| p[3]).collect();
        let alpha = convolve(
            &alpha,
            (self.width, self.height),
            (target.width, target.height),
            PixelType::U8,
            FilterType::CatmullRom,
        )?;
        for (pixel, alpha) in target.rgba.chunks_exact_mut(4).zip(alpha) {
            pixel[3] = alpha;
        }
        Ok(())
    }
}

/// Pixels fainter than this carry no trustworthy colour. Many tools store plain
/// black or white there.
const VISIBLE_ALPHA: u8 = 24;

struct Level {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

/// Give transparent pixels the colour of the visible pixels next to them, so
/// that the invisible black or white behind a cut-out does not blend into its
/// edge. Alpha is not changed. Returns false when there is nothing to do.
pub fn bleed_transparent_pixels(rgba: &mut [u8], width: u32, height: u32) -> bool {
    let (width, height) = (width as usize, height as usize);
    let hidden = rgba
        .chunks_exact(4)
        .filter(|p| p[3] < VISIBLE_ALPHA)
        .count();
    if hidden == 0 || hidden == width * height {
        return false;
    }
    // Average the visible colours into ever smaller images ...
    let mut levels: Vec<Level> = Vec::new();
    let (mut w, mut h) = (width, height);
    while w > 1 || h > 1 {
        let (next_w, next_h) = (w.div_ceil(2), h.div_ceil(2));
        let mut data = vec![0f32; next_w * next_h * 4];
        for y in 0..h {
            for x in 0..w {
                let from = (y * w + x) * 4;
                let to = ((y >> 1) * next_w + (x >> 1)) * 4;
                if let Some(source) = levels.last() {
                    if source.data[from + 3] == 0.0 {
                        continue;
                    }
                    for c in 0..3 {
                        data[to + c] += source.data[from + c];
                    }
                    data[to + 3] += 1.0;
                } else if rgba[from + 3] >= VISIBLE_ALPHA {
                    // Solid pixels say more about the colour than faint ones.
                    let weight = f32::from(rgba[from + 3]);
                    for c in 0..3 {
                        data[to + c] += f32::from(rgba[from + c]) * weight;
                    }
                    data[to + 3] += weight;
                }
            }
        }
        for cell in data.chunks_exact_mut(4) {
            let weight = cell[3];
            if weight != 0.0 {
                cell[0] /= weight;
                cell[1] /= weight;
                cell[2] /= weight;
                cell[3] = 1.0;
            }
        }
        levels.push(Level {
            width: next_w,
            height: next_h,
            data,
        });
        (w, h) = (next_w, next_h);
    }
    // ... and fill the gaps from the smallest image back to the largest.
    for i in (0..levels.len().saturating_sub(1)).rev() {
        let (fine, coarse) = levels.split_at_mut(i + 1);
        let (level, coarse) = (&mut fine[i], &coarse[0]);
        for y in 0..level.height {
            for x in 0..level.width {
                let to = (y * level.width + x) * 4;
                if level.data[to + 3] != 0.0 {
                    continue;
                }
                let from = ((y >> 1) * coarse.width + (x >> 1)) * 4;
                level.data[to..to + 3].copy_from_slice(&coarse.data[from..from + 3]);
                level.data[to + 3] = 1.0;
            }
        }
    }
    let Some(first) = levels.first() else {
        return false;
    };
    for y in 0..height {
        for x in 0..width {
            let to = (y * width + x) * 4;
            if rgba[to + 3] >= VISIBLE_ALPHA {
                continue;
            }
            let from = ((y >> 1) * first.width + (x >> 1)) * 4;
            for c in 0..3 {
                rgba[to + c] = first.data[from + c].round() as u8;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Pixels {
        let data = (0..width * height * 4).map(|i| (i * 7 % 251) as u8);
        Pixels::new(width, height, data.collect()).unwrap()
    }

    #[test]
    fn every_transform_can_be_undone() {
        let image = picture(5, 3);
        let mut seen = Vec::new();
        for t in 0..TRANSFORMS {
            let mut turned = vec![0; image.rgba.len()];
            turn(&image.rgba, 5, 3, t, false, &mut turned);
            let (w, h) = if t & 4 != 0 { (3, 5) } else { (5, 3) };
            let mut back = vec![0; image.rgba.len()];
            turn(&turned, w, h, t, true, &mut back);
            assert_eq!(back, image.rgba, "transform {t}");
            assert!(!seen.contains(&turned), "transform {t} repeats another");
            seen.push(turned);
        }
        // Mirrored left to right: the first pixel is the last of the first row.
        assert_eq!(seen[1][..4], image.rgba[16..20]);
    }

    /// The test "transparent pixels take the colour of the edge" of version 2.
    #[test]
    fn transparent_pixels_take_the_colour_of_the_edge() {
        let (width, height) = (9, 5);
        let mut rgba = vec![0u8; width * height * 4];
        for y in 0..height {
            for x in 0..2 {
                let at = (y * width + x) * 4;
                rgba[at..at + 4].copy_from_slice(&[200, 100, 50, 255]);
            }
        }
        let before = rgba.clone();
        assert!(bleed_transparent_pixels(&mut rgba, 9, 5));
        for (pixel, old) in rgba.chunks(4).zip(before.chunks(4)) {
            assert_eq!(pixel[..3], [200, 100, 50]);
            assert_eq!(pixel[3], old[3]);
        }
        assert!(!bleed_transparent_pixels(&mut [0; 16], 2, 2));
        assert!(!bleed_transparent_pixels(&mut [255; 16], 2, 2));
    }

    #[test]
    fn resizing_keeps_channels_apart() {
        let mut image = picture(8, 8);
        for pixel in image.rgba.chunks_mut(4) {
            pixel.copy_from_slice(&[10, 200, 30, 0]);
        }
        let big = image.resize(13, 21).unwrap();
        assert_eq!((big.width, big.height), (13, 21));
        // The colour of invisible pixels stays.
        assert!(big.rgba.chunks(4).all(|p| p == [10, 200, 30, 0]));
        assert!(image.has_alpha());
        let mut target = picture(16, 16);
        image.copy_alpha_to(&mut target).unwrap();
        assert!(target.rgba.chunks(4).all(|p| p[3] == 0));
        assert!(Pixels::new(2, 2, vec![0; 3]).is_err());
        assert!(buffer(u32::MAX, u32::MAX, 4).is_err());
    }
}
