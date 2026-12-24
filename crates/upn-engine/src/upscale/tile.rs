//! One tile of an image: its pixels to the GPU, the model, and the result back
//! to the caller's memory.

use super::Rect;
use crate::gpu::Buffer;
use crate::runner::{Area, Plan};
use crate::Result;

/// The pixels of one direction that a plan reads when it starts at `start`,
/// which may lie outside of the image: (first, number). Mirroring at the edges
/// of this window gives the same as at the edges of the image, see
/// load_rgba.comp.
fn window(start: i64, plan: u32, length: u32) -> (u32, u32) {
    let (length, end) = (i64::from(length), start + i64::from(plan));
    let mut first = start.clamp(0, length - 1);
    let mut after = end.clamp(1, length);
    if start < 0 {
        after = after.max((1 - start).min(length));
    }
    if end > length {
        first = first.min((2 * (length - 1) - (end - 1)).max(0));
    }
    (first as u32, (after - first) as u32)
}

/// The input image of a run.
pub(super) struct Image<'a> {
    pub rgba: &'a [u8],
    pub size: [u32; 2],
    pub padding: u32,
    pub scale: u32,
}

impl Image<'_> {
    /// Run the tile whose own pixels start at `origin` and write its pixels of
    /// `keep`, in input pixels, to the result. Returns the GPU time.
    #[allow(clippy::too_many_arguments)]
    pub fn tile(
        &self,
        plan: &mut Plan,
        input: &mut Buffer,
        output: &mut Buffer,
        origin: [u32; 2],
        keep: Rect,
        into: &mut [u8],
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Option<f64>> {
        let scale = self.scale;
        let start = origin.map(|o| i64::from(o) - i64::from(self.padding));
        let (left, width) = window(start[0], plan.width, self.size[0]);
        let (top, height) = window(start[1], plan.height, self.size[1]);
        let row = width as usize * 4;
        let image_row = self.size[0] as usize * 4;
        let upload = &mut input.as_mut_slice()[..row * height as usize];
        let first = top as usize * image_row + left as usize * 4;
        if width == self.size[0] {
            upload.copy_from_slice(&self.rgba[first..][..upload.len()]);
        } else {
            for (y, to) in upload.chunks_exact_mut(row).enumerate() {
                to.copy_from_slice(&self.rgba[first + y * image_row..][..row]);
            }
        }
        let loaded = plan.load_timed(
            input,
            [width, height],
            (start[0] - i64::from(left)) as i32,
            (start[1] - i64::from(top)) as i32,
        )?;
        plan.run(progress)?;
        let ran = plan.seconds().map(|(all, _)| all);
        let area = Area {
            x: 0,
            y: 0,
            width: keep.width * scale,
            height: keep.height * scale,
        };
        let from = [
            (self.padding + keep.x - origin[0]) * scale,
            (self.padding + keep.y - origin[1]) * scale,
        ];
        let stored = plan.store_timed(from, output, area.width, area)?;

        let row = area.width as usize * 4;
        let into_row = image_row * scale as usize;
        let result = &output.as_mut_slice()[..row * area.height as usize];
        let first = (keep.y * scale) as usize * into_row + (keep.x * scale) as usize * 4;
        if row == into_row {
            into[first..][..result.len()].copy_from_slice(result);
        } else {
            for (y, from) in result.chunks_exact(row).enumerate() {
                into[first + y * into_row..][..row].copy_from_slice(from);
            }
        }
        Ok(loaded
            .zip(ran)
            .zip(stored)
            .map(|((load, run), store)| load + run + store))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window has to hold every pixel that the shader would read from the
    /// whole image, at the same place after mirroring.
    #[test]
    fn a_window_mirrors_like_the_image() {
        // As in load_rgba.comp.
        let mirror = |i: i64, length: i64| {
            let q = i.abs();
            let last = length - 1;
            (last - (last - q).abs()).clamp(0, last)
        };
        for length in 1..40u32 {
            for plan in 1..50u32 {
                // A tile always starts before the image ends and reaches into it.
                for start in (1 - i64::from(plan)).max(-20)..length.into() {
                    let (first, count) = window(start, plan, length);
                    assert!(count <= length.min(plan) && first + count <= length);
                    for i in start..start + i64::from(plan) {
                        let inside = mirror(i - i64::from(first), count.into());
                        assert_eq!(
                            inside + i64::from(first),
                            mirror(i, length.into()),
                            "{i} of {length}, {plan} from {start}"
                        );
                    }
                }
            }
        }
    }
}
