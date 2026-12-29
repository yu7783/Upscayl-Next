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

/// The blur of the difference of pictures in `Restore`, in input pixels.
const RESTORE_SIGMA: f32 = 1.0;
/// How much of the difference is given back. All of it brings noise back.
const RESTORE_STRENGTH: f32 = 0.5;
/// Goes up when `Restore` changes what video frames look like, so that a
/// session is not finished with another method.
pub(crate) const RESTORE_VERSION: u32 = 1;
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
        app.upscalers.release_others(job, &spec, &options.gpu)?;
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

/// `Restore` for a picture, with the blur.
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
    let size = (result.width, result.height);
    let from = (input.width, input.height);
    Restore::pictures().apply(job, &mut result.rgba, size, &input.rgba, from)
}

/// Bring colour and brightness of a result closer to those of its input: the
/// difference between the input and the result shrunk to its size is added,
/// enlarged, at `RESTORE_STRENGTH`. Alpha is not touched.
///
/// Pictures blur the difference first, so that no edges and no grain come back.
/// The frames of videos do without, which the measurements found better.
///
/// The tables and buffers are kept for the next call, so that the frames of a
/// video need no new ones.
pub(crate) struct Restore {
    /// Of the Gaussian over the difference; none for no blur.
    kernel: Option<Vec<f32>>,
    /// The sizes of input and result that the tables are for.
    sizes: [usize; 4],
    /// Area average from the result to the input, ...
    columns: Vec<(usize, Vec<f32>)>,
    lines: Vec<(usize, Vec<f32>)>,
    /// ... and bicubic back.
    wider: Vec<[(usize, f32); 4]>,
    taller: Vec<[(usize, f32); 4]>,
    /// The difference at the size of the input, in steps of 1 / `FINE`.
    difference: Vec<i16>,
    /// Blurred along the rows only, before it is blurred down the columns.
    across: Vec<i16>,
}

impl Restore {
    pub(crate) fn pictures() -> Restore {
        Restore::new(Some(gaussian(RESTORE_SIGMA)))
    }

    pub(crate) fn frames() -> Restore {
        Restore::new(None)
    }

    fn new(kernel: Option<Vec<f32>>) -> Restore {
        Restore {
            kernel,
            sizes: [0; 4],
            columns: Vec::new(),
            lines: Vec::new(),
            wider: Vec::new(),
            taller: Vec::new(),
            difference: Vec::new(),
            across: Vec::new(),
        }
    }

    /// Change `result` (RGBA of size `large` x `tall`), made from `input`
    /// (RGBA of size `width` x `height`, not larger in either direction for
    /// pictures). Runs on all processors.
    pub(crate) fn apply(
        &mut self,
        job: &JobContext,
        result: &mut [u8],
        (large, tall): (u32, u32),
        input: &[u8],
        (width, height): (u32, u32),
    ) -> Result<()> {
        let (large, tall) = (large as usize, tall as usize);
        let (width, height) = (width as usize, height as usize);
        let row = width * 3;
        if self.sizes != [width, height, large, tall] {
            self.sizes = [width, height, large, tall];
            self.columns = areas(large, width);
            self.lines = areas(tall, height);
            self.wider = cubic(width, large);
            self.taller = cubic(height, tall);
            self.difference.resize(row * height, 0);
            if self.kernel.is_some() {
                self.across.resize(row * height, 0);
            }
        }
        let (columns, lines) = (&self.columns, &self.lines);

        // The difference of one row at the size of the input.
        let differ = |y: usize, shrunk: &mut [f32]| {
            shrunk.fill(0.0);
            let (top, weights) = &lines[y];
            for (line, &down) in (*top..).zip(weights) {
                let from = &result[line * large * 4..][..large * 4];
                for ((left, weights), to) in columns.iter().zip(shrunk.chunks_exact_mut(3)) {
                    for (pixel, &along) in from[left * 4..].chunks_exact(4).zip(weights) {
                        for (to, &value) in to.iter_mut().zip(pixel) {
                            *to += down * along * f32::from(value);
                        }
                    }
                }
            }
            let pixels = input[y * width * 4..][..width * 4].chunks_exact(4);
            for (difference, pixel) in shrunk.chunks_exact_mut(3).zip(pixels) {
                for (difference, &value) in difference.iter_mut().zip(pixel) {
                    *difference = f32::from(value) - *difference;
                }
            }
        };
        let line = || vec![0f32; row];
        match &self.kernel {
            None => each_row(job, &mut self.difference, row, line, |y, shrunk, out| {
                differ(y, shrunk);
                for (to, &value) in out.iter_mut().zip(shrunk.iter()) {
                    *to = (value * FINE).round() as i16;
                }
            })?,
            Some(kernel) => {
                let radius = (kernel.len() / 2) as isize;
                // Blurred along the rows ...
                each_row(job, &mut self.across, row, line, |y, shrunk, out| {
                    differ(y, shrunk);
                    for (i, to) in out.iter_mut().enumerate() {
                        let (x, c) = ((i / 3) as isize, i % 3);
                        let sum: f32 = (-radius..=radius)
                            .zip(kernel)
                            .map(|(at, weight)| shrunk[reflect(x + at, width) * 3 + c] * weight)
                            .sum();
                        *to = (sum * FINE).round() as i16;
                    }
                })?;
                // ... and down the columns.
                let across = &self.across;
                each_row(job, &mut self.difference, row, line, |y, sum, out| {
                    sum.fill(0.0);
                    for (at, &weight) in (-radius..=radius).zip(kernel) {
                        let from = &across[reflect(y as isize + at, height) * row..][..row];
                        for (sum, &value) in sum.iter_mut().zip(from) {
                            *sum += f32::from(value) * weight;
                        }
                    }
                    for (to, sum) in out.iter_mut().zip(sum.iter()) {
                        *to = sum.round() as i16;
                    }
                })?;
            }
        }

        let (wider, taller, difference) = (&self.wider, &self.taller, &self.difference);
        each_row(job, result, large * 4, line, |y, line, out| {
            line.fill(0.0);
            for &(from, weight) in &taller[y] {
                let weight = weight * RESTORE_STRENGTH / FINE;
                for (to, &value) in line.iter_mut().zip(&difference[from * row..][..row]) {
                    *to += f32::from(value) * weight;
                }
            }
            for (pixel, taps) in out.chunks_exact_mut(4).zip(wider) {
                for (c, value) in pixel.iter_mut().take(3).enumerate() {
                    let add: f32 = taps.iter().map(|&(x, w)| line[x * 3 + c] * w).sum();
                    // The cast clamps to 0..255.
                    *value = (f32::from(*value) + add).round() as u8;
                }
            }
        })
    }
}

/// Call `work` for every row of `data`, on all processors. Each thread has its
/// own `scratch`.
fn each_row<T: Send, S>(
    job: &JobContext,
    data: &mut [T],
    row: usize,
    scratch: impl Fn() -> S + Sync,
    work: impl Fn(usize, &mut S, &mut [T]) + Sync,
) -> Result<()> {
    let rows = data.len() / row;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = rows.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (n, part) in data.chunks_mut(band * row).enumerate() {
            let (scratch, work) = (&scratch, &work);
            scope.spawn(move || {
                let mut own = scratch();
                for (y, line) in part.chunks_mut(row).enumerate() {
                    if job.stopped() {
                        return;
                    }
                    work(n * band + y, &mut own, line);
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
