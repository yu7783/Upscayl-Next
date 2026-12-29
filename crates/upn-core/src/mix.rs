//! What upscales one picture: a model, or the mixture of an effort level. Every
//! picture job, the preview and the region preview go through `picture`.

use std::path::Path;
use std::sync::Arc;

use crate::content;
use crate::effort::{self, Effort, Part, Recipe, WHOLE};
use crate::family::AUTO_ID;
use crate::jobs::JobContext;
use crate::models;
use crate::pixels::bleed_transparent_pixels;
use crate::upscale::{Options, Progress};
use crate::{App, Error, Pixels, Result};

/// The blur of the difference in `restore`, in input pixels.
const RESTORE_SIGMA: f32 = 1.0;
/// Steps per grey level of the stored difference.
const FINE: f32 = 64.0;

/// Whether a job looks at each picture and may run more than one model.
pub(crate) fn mixes(effort: Effort, id: &str) -> bool {
    id == AUTO_ID && effort.mixes()
}

/// What a job runs for this picture. Below high the id stays as it is: the page
/// and the command line have resolved "Auto" already.
pub fn recipe(effort: Effort, id: &str, image: &Pixels) -> Recipe {
    if !mixes(effort, id) {
        return Recipe::single(id);
    }
    let shares = content::look(&image.rgba, image.width, image.height);
    effort::picture_recipe(effort, id, &shares)
}

/// The model of a recipe that is nothing but that model.
pub(crate) fn plain(recipe: &Recipe) -> Option<&str> {
    match recipe.parts.as_slice() {
        [part] if !part.tta && !recipe.restore => Some(&part.model),
        _ => None,
    }
}

/// Upscale `image` as `recipe` says: every part at the size of `options`, mixed
/// by weight, then restored. A plain recipe is `Upscalers::picture` itself.
///
/// Besides the result of the part that runs, only the sums are kept (6 bytes per
/// pixel of the result).
pub fn picture(
    app: &App,
    job: &Arc<JobContext>,
    image: &Pixels,
    recipe: &Recipe,
    models_dir: Option<&Path>,
    options: &Options,
    progress: &mut dyn FnMut(Progress),
) -> Result<Pixels> {
    let locate = |id: &str| models::locate(id, models_dir, &app.paths);
    if let Some(id) = plain(recipe) {
        return app
            .upscalers
            .picture(job, image, &locate(id)?, options, progress);
    }
    // TTA runs the model eight times.
    let cost = |part: &Part| if options.tta || part.tta { 8.0 } else { 1.0 };
    let total: f32 = recipe.parts.iter().map(cost).sum();
    let (mut done, mut shown, mut resized) = (0.0f32, 0.0f32, false);
    let mut sums = Vec::new();
    // The size of the first result, which all others get.
    let mut size = (0, 0);
    let mut mixed: Option<Pixels> = None;
    for (n, part) in recipe.parts.iter().enumerate() {
        job.check()?;
        let spec = locate(&part.model)?;
        let own = Options {
            tta: options.tta || part.tta,
            ..options.clone()
        };
        let share = cost(part) / total;
        let mut report = |message: Progress| match message {
            Progress::Fraction(f) => {
                let at = done + share * f.clamp(0.0, 1.0);
                if at > shown {
                    shown = at;
                    progress(Progress::Fraction(at.min(1.0)));
                }
            }
            // Said once, when all models are done.
            Progress::Resizing => resized = true,
            other => progress(other),
        };
        let mut result = app
            .upscalers
            .picture(job, image, &spec, &own, &mut report)?;
        let last = n + 1 == recipe.parts.len();
        done = if last { 1.0 } else { done + share };
        if done > shown {
            shown = done;
            progress(Progress::Fraction(done));
        }
        if recipe.parts.len() > 1 {
            if n == 0 {
                size = (result.width, result.height);
                sums = zeros(result.width, result.height)?;
            } else if (result.width, result.height) != size {
                // Only for `Size::Native` with models of different scales.
                result = result.resize(size.0, size.1)?;
            }
            if last {
                finish(&sums, &mut result.rgba, part.weight);
            } else {
                add(&mut sums, &result.rgba, part.weight);
            }
        }
        if last {
            mixed = Some(result);
        }
    }
    drop(sums);
    let mut result = mixed.ok_or_else(|| Error::failed("Nothing was upscaled."))?;
    job.check()?;
    if resized || recipe.restore {
        progress(Progress::Resizing);
    }
    if recipe.restore {
        // Compared with what the models were given: see `Upscalers::picture`.
        if options.keep_alpha && image.has_alpha() {
            let mut input = image.clone();
            bleed_transparent_pixels(&mut input.rgba, input.width, input.height);
            restore(job, &mut result, &input)?;
        } else {
            restore(job, &mut result, image)?;
        }
    }
    Ok(result)
}

/// Sums of three colours for every pixel, all 0.
fn zeros(width: u32, height: u32) -> Result<Vec<u16>> {
    let too_large = || Error::Failed(format!("The picture is too large ({width}x{height})."));
    let count = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(3))
        .ok_or_else(too_large)?;
    let mut sums = Vec::new();
    sums.try_reserve_exact(count).map_err(|_| too_large())?;
    sums.resize(count, 0);
    Ok(sums)
}

/// Add the colours, times `weight`, to the sums. All weights together are
/// `WHOLE`, so that nothing overflows.
fn add(sums: &mut [u16], rgba: &[u8], weight: u16) {
    for (sum, pixel) in sums.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
        for (sum, &value) in sum.iter_mut().zip(pixel) {
            *sum += u16::from(value) * weight;
        }
    }
}

/// Write the mixture into the last result, which keeps its alpha.
fn finish(sums: &[u16], rgba: &mut [u8], weight: u16) {
    for (sum, pixel) in sums.chunks_exact(3).zip(rgba.chunks_exact_mut(4)) {
        for (&sum, value) in sum.iter().zip(pixel) {
            let all = sum + u16::from(*value) * weight;
            *value = ((all + WHOLE / 2) / WHOLE) as u8;
        }
    }
}

/// Give colour and brightness of `result` those of `input` again: the difference
/// between the input and the result shrunk to its size is blurred, so that no
/// edges and no grain come back, and added enlarged. Alpha is not touched.
///
/// A result that is smaller than the input (custom width) is compared with the
/// input shrunk to its size: it cannot have the fine detail of the input, which
/// would come back as moire.
fn restore(job: &JobContext, result: &mut Pixels, input: &Pixels) -> Result<()> {
    let small;
    let input = if result.width < input.width || result.height < input.height {
        small = input.resize(result.width, result.height)?;
        &small
    } else {
        input
    };
    let (width, height) = (input.width as usize, input.height as usize);
    let (large, tall) = (result.width as usize, result.height as usize);
    let row = width * 3;
    let columns = areas(large, width);
    let lines = areas(tall, height);
    let kernel = gaussian(RESTORE_SIGMA);
    let radius = (kernel.len() / 2) as isize;

    // The difference at the size of the input, blurred along the rows ...
    let mut across = vec![0i16; row * height];
    each_row(job, &mut across, row, |y, out| {
        let mut shrunk = vec![0f32; row];
        let (top, weights) = &lines[y];
        for (line, &down) in (*top..).zip(weights) {
            let from = &result.rgba[line * large * 4..][..large * 4];
            for ((left, weights), to) in columns.iter().zip(shrunk.chunks_exact_mut(3)) {
                for (pixel, &along) in from[left * 4..].chunks_exact(4).zip(weights) {
                    for (to, &value) in to.iter_mut().zip(pixel) {
                        *to += down * along * f32::from(value);
                    }
                }
            }
        }
        let pixels = input.rgba[y * width * 4..][..width * 4].chunks_exact(4);
        for (difference, pixel) in shrunk.chunks_exact_mut(3).zip(pixels) {
            for (difference, &value) in difference.iter_mut().zip(pixel) {
                *difference = f32::from(value) - *difference;
            }
        }
        for (i, to) in out.iter_mut().enumerate() {
            let (x, c) = ((i / 3) as isize, i % 3);
            let sum: f32 = (-radius..=radius)
                .zip(&kernel)
                .map(|(at, weight)| shrunk[reflect(x + at, width) * 3 + c] * weight)
                .sum();
            *to = (sum * FINE).round() as i16;
        }
    })?;
    // ... and down the columns.
    let mut blurred = vec![0i16; row * height];
    each_row(job, &mut blurred, row, |y, out| {
        let mut sum = vec![0f32; row];
        for (at, &weight) in (-radius..=radius).zip(&kernel) {
            let from = &across[reflect(y as isize + at, height) * row..][..row];
            for (sum, &value) in sum.iter_mut().zip(from) {
                *sum += f32::from(value) * weight;
            }
        }
        for (to, sum) in out.iter_mut().zip(sum) {
            *to = sum.round() as i16;
        }
    })?;
    drop(across);

    let columns = cubic(width, large);
    let lines = cubic(height, tall);
    each_row(job, &mut result.rgba, large * 4, |y, out| {
        let mut line = vec![0f32; row];
        for &(from, weight) in &lines[y] {
            for (to, &value) in line.iter_mut().zip(&blurred[from * row..][..row]) {
                *to += f32::from(value) * weight / FINE;
            }
        }
        for (pixel, taps) in out.chunks_exact_mut(4).zip(&columns) {
            for (c, value) in pixel.iter_mut().take(3).enumerate() {
                let add: f32 = taps.iter().map(|&(x, w)| line[x * 3 + c] * w).sum();
                // The cast clamps to 0..255.
                *value = (f32::from(*value) + add).round() as u8;
            }
        }
    })
}

/// Call `work` for every row of `data`, on all processors.
fn each_row<T: Send>(
    job: &JobContext,
    data: &mut [T],
    row: usize,
    work: impl Fn(usize, &mut [T]) + Sync,
) -> Result<()> {
    let rows = data.len() / row;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = rows.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (n, part) in data.chunks_mut(band * row).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (y, line) in part.chunks_mut(row).enumerate() {
                    if job.stopped() {
                        return;
                    }
                    work(n * band + y, line);
                }
            });
        }
    });
    job.check()
}

/// Area average from `from` pixels to `to`: for each the first pixel it covers
/// and the weights from there.
fn areas(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (start, end) = (i as f64 * step, (i + 1) as f64 * step);
            let first = (start as usize).min(from - 1);
            let last = (end.ceil() as usize).clamp(first + 1, from);
            let weights = (first..last)
                .map(|k| ((end.min((k + 1) as f64) - start.max(k as f64)) / step) as f32)
                .collect();
            (first, weights)
        })
        .collect()
}

/// Bicubic enlargement from `from` pixels to `to`: the four pixels and weights
/// of each, as OpenCV has them (the measurements used it).
fn cubic(from: usize, to: usize) -> Vec<[(usize, f32); 4]> {
    const A: f32 = -0.75;
    let weight = |d: f32| {
        let d = d.abs();
        if d <= 1.0 {
            ((A + 2.0) * d - (A + 3.0)) * d * d + 1.0
        } else {
            (((d - 5.0) * d + 8.0) * d - 4.0) * A
        }
    };
    (0..to)
        .map(|i| {
            let centre = (i as f64 + 0.5) * from as f64 / to as f64 - 0.5;
            let base = centre.floor();
            let part = (centre - base) as f32;
            std::array::from_fn(|k| {
                let at = base as isize + k as isize - 1;
                let at = at.clamp(0, from as isize - 1) as usize;
                (at, weight(k as f32 - 1.0 - part))
            })
        })
        .collect()
}

/// A Gaussian kernel of odd length that sums to 1.
fn gaussian(sigma: f32) -> Vec<f32> {
    let radius = (4.0 * sigma).ceil() as i32;
    let mut kernel: Vec<f32> = (-radius..=radius)
        .map(|x| (-((x * x) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|w| *w /= sum);
    kernel
}

/// The pixel at `i` of a side of `length`, mirrored at its ends.
fn reflect(mut i: isize, length: usize) -> usize {
    let length = length as isize;
    loop {
        if i < 0 {
            i = -1 - i;
        } else if i >= length {
            i = 2 * length - 1 - i;
        } else {
            return i as usize;
        }
    }
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod tests;
