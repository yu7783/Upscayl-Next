//! How much work "Auto" puts into a picture: which models run, how their
//! results are averaged and how the average is made to fit the input again.
//!
//! Measured on 39 crops of photos, drawings and text at 2x and 4x: the model
//! for the content alone gives the hardest edges, every further model moves the
//! result closer to the original and makes it softer. The correction helps at
//! every level. Eight flipped runs cost more than a third model and gain less.

use std::sync::Arc;

use crate::content::Shares;
use crate::family::CORE_ID;
use crate::jobs::JobContext;
use crate::pixels::Pixels;
use crate::upscale::Size;
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    XHigh,
}

impl Effort {
    pub const ALL: [Effort; 4] = [Effort::Low, Effort::Medium, Effort::High, Effort::XHigh];

    pub fn name(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
        }
    }

    pub fn named(name: &str) -> Option<Effort> {
        Self::ALL.into_iter().find(|effort| effort.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Anime,
    Text,
}

impl Kind {
    pub fn of(shares: &Shares) -> Kind {
        if shares.anime > shares.real && shares.anime > shares.text {
            Kind::Anime
        } else if shares.text > shares.real {
            Kind::Text
        } else {
            Kind::Photo
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Photo => "photo",
            Kind::Anime => "anime",
            Kind::Text => "text",
        }
    }

    /// The one bundled model that suits this content best.
    pub fn model(self) -> &'static str {
        match self {
            Kind::Photo => "upscayl-standard-4x",
            Kind::Anime => "digital-art-4x",
            Kind::Text => "upscayl-lite-4x",
        }
    }
}

/// What "Auto" does with a picture. Its id takes the place of a model id in
/// requests, file names and lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub effort: Effort,
    pub kind: Kind,
}

const PREFIX: &str = "orca-auto-";

impl Plan {
    /// For example "orca-auto-high-photo".
    pub fn id(self) -> String {
        format!("{PREFIX}{}-{}", self.effort.name(), self.kind.name())
    }

    pub fn parse(id: &str) -> Option<Plan> {
        let (effort, kind) = id.strip_prefix(PREFIX)?.split_once('-')?;
        Some(Plan {
            effort: Effort::named(effort)?,
            kind: [Kind::Photo, Kind::Anime, Kind::Text]
                .into_iter()
                .find(|known| known.name() == kind)?,
        })
    }

    /// The models that run, the one for the content first. Their results count
    /// the same. All of them may be used commercially.
    pub fn models(self) -> &'static [&'static str] {
        match (self.effort, self.kind) {
            // Small text needs its own model, which is fast anyway.
            (Effort::Low | Effort::Medium, Kind::Text) => &["upscayl-lite-4x"],
            (Effort::Low, _) => &[CORE_ID],
            (Effort::Medium, Kind::Photo) => &["upscayl-standard-4x"],
            (Effort::Medium, Kind::Anime) => &["digital-art-4x"],
            (Effort::High, Kind::Photo) => &["upscayl-standard-4x", CORE_ID],
            (Effort::High, Kind::Anime) => &["digital-art-4x", CORE_ID],
            // Orca SR Core blurs text, this one does not.
            (Effort::High, Kind::Text) => &["upscayl-lite-4x", "digital-art-4x"],
            (Effort::XHigh, Kind::Photo) => &["upscayl-standard-4x", "high-fidelity-4x", CORE_ID],
            (Effort::XHigh, Kind::Anime) => &["digital-art-4x", "realesr-animevideov3-x4", CORE_ID],
            (Effort::XHigh, Kind::Text) => &["upscayl-lite-4x", "digital-art-4x", CORE_ID],
        }
    }
}

/// The scale at which the results are averaged: 2 is enough, and faster, when
/// nothing larger is asked for.
pub(crate) fn working_scale(size: Size, width: u32) -> u32 {
    match size {
        Size::Scale(scale) if scale <= 2 => 2,
        Size::Width(wanted) if u64::from(wanted) <= u64::from(width) * 2 => 2,
        _ => 4,
    }
}

/// How often a model with this scale of its own runs over its own result.
pub(crate) fn runs(native: u32, scale: u32) -> u32 {
    if native < scale {
        2
    } else {
        1
    }
}

/// Input pixels a model reads, as a multiple of the picture.
pub(crate) fn reads(native: u32, scale: u32) -> u32 {
    if runs(native, scale) == 2 {
        1 + native * native
    } else {
        1
    }
}

/// Take `next` into the average of `count` pictures of the same size.
pub(crate) fn add(average: &mut Pixels, next: &Pixels, count: u16) {
    let (old, all) = (i32::from(count), i32::from(count) + 1);
    for (a, &b) in average.rgba.iter_mut().zip(&next.rgba) {
        *a = ((i32::from(*a) * old + i32::from(b) + all / 2) / all) as u8;
    }
}

fn luma(p: &[u8]) -> i32 {
    (54 * i32::from(p[0]) + 183 * i32::from(p[1]) + 19 * i32::from(p[2])) >> 8
}

/// Whether the 8x8 blocks of a JPEG file show: steps on their borders are
/// stronger than those next to them.
pub(crate) fn shows_blocks(image: &Pixels) -> bool {
    const LIMIT: f64 = 1.05;
    let (width, height) = (image.width as usize, image.height as usize);
    if width < 32 || height < 32 {
        return false;
    }
    let at = |x: usize, y: usize| luma(&image.rgba[(y * width + x) * 4..]);
    // By the place of the step within a block; real edges count little.
    let (mut across, mut down) = ([0u64; 8], [0u64; 8]);
    for y in 0..height / 8 * 8 {
        for x in 0..width / 8 * 8 - 1 {
            let here = at(x, y);
            across[x % 8] += (at(x + 1, y) - here).unsigned_abs().min(24) as u64;
            if y + 1 < height / 8 * 8 {
                down[y % 8] += (at(x, y + 1) - here).unsigned_abs().min(24) as u64;
            }
        }
    }
    let count = (width * height) as f64 / 8.0;
    let ratio = |sums: [u64; 8]| {
        let mean = |i: usize| sums[i] as f64 / count + 0.05;
        2.0 * mean(7) / (mean(6) + mean(0))
    };
    (ratio(across) + ratio(down)) / 2.0 > LIMIT
}

/// Gaussian blur with sigma 2 of rows of three values.
fn blur(data: &[f32], width: usize, height: usize) -> Vec<f32> {
    const RADIUS: usize = 6;
    let mut kernel = [0f32; 2 * RADIUS + 1];
    for (i, k) in kernel.iter_mut().enumerate() {
        let d = i as f32 - RADIUS as f32;
        *k = (-d * d / 8.0).exp();
    }
    let sum: f32 = kernel.iter().sum();
    let place = |at: usize, i: usize, size: usize| (at + i).saturating_sub(RADIUS).min(size - 1);
    let mut rows = vec![0f32; data.len()];
    for y in 0..height {
        for x in 0..width {
            for (i, k) in kernel.iter().enumerate() {
                let from = (y * width + place(x, i, width)) * 3;
                for c in 0..3 {
                    rows[(y * width + x) * 3 + c] += data[from + c] * k / sum;
                }
            }
        }
    }
    let mut result = vec![0f32; data.len()];
    for (y, row) in result.chunks_exact_mut(width * 3).enumerate() {
        for (i, k) in kernel.iter().enumerate() {
            let from = place(y, i, height) * width * 3;
            for (to, value) in row.iter_mut().zip(&rows[from..from + width * 3]) {
                *to += value * k / sum;
            }
        }
    }
    result
}

/// Catmull-Rom weights of the four values around each of `scale` places.
fn weights(scale: usize) -> Vec<(isize, [f32; 4])> {
    (0..scale)
        .map(|i| {
            let at = (i as f32 + 0.5) / scale as f32 - 0.5;
            let start = at.floor();
            let t = at - start;
            let (t2, t3) = (t * t, t * t * t);
            let w = [
                -0.5 * t3 + t2 - 0.5 * t,
                1.5 * t3 - 2.5 * t2 + 1.0,
                -1.5 * t3 + 2.0 * t2 + 0.5 * t,
                0.5 * t3 - 0.5 * t2,
            ];
            (start as isize - 1, w)
        })
        .collect()
}

/// Move `result`, which has a whole multiple of the size of `input`, so that it
/// fits the input when scaled down. This brings back shifted colours and
/// details the models invented over. With `blocks` differences as small as the
/// noise of a JPEG file are left out, which would come back otherwise.
pub(crate) fn correct(
    result: &mut Pixels,
    input: &Pixels,
    blocks: bool,
    job: &Arc<JobContext>,
) -> Result<()> {
    const NOISE: f32 = 10.0;
    let (width, height) = (input.width as usize, input.height as usize);
    let scale = (result.width / input.width.max(1)) as usize;
    if scale == 0
        || result.width as usize != width * scale
        || result.height as usize != height * scale
    {
        return Err(Error::failed("The results do not fit the picture."));
    }
    let big = width * scale;
    let mut missing = Vec::new();
    missing
        .try_reserve_exact(width * height * 3)
        .map_err(|_| Error::failed("Not enough memory for a picture of this size."))?;
    let area = (scale * scale) as f32;
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 3];
            for row in 0..scale {
                let from = ((y * scale + row) * big + x * scale) * 4;
                for p in result.rgba[from..from + scale * 4].chunks_exact(4) {
                    for (sum, &value) in sum.iter_mut().zip(p) {
                        *sum += u32::from(value);
                    }
                }
            }
            let from = (y * width + x) * 4;
            missing.extend((0..3).map(|c| f32::from(input.rgba[from + c]) - sum[c] as f32 / area));
        }
    }
    job.check()?;
    if blocks {
        let coarse = blur(&missing, width, height);
        for (value, coarse) in missing.iter_mut().zip(coarse) {
            let fine = *value - coarse;
            *value = coarse + 0.5 * fine.signum() * (fine.abs() - NOISE).max(0.0);
        }
        job.check()?;
    } else {
        missing.iter_mut().for_each(|value| *value *= 0.5);
    }

    // Added in bands, so that the enlarged difference is never in memory whole.
    let weights = weights(scale);
    let clamp = |at: isize, size: usize| at.clamp(0, size as isize - 1) as usize;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let band = height.div_ceil(threads).max(1);
    let (missing, weights) = (&missing, &weights);
    std::thread::scope(|scope| {
        for (number, rows) in result.rgba.chunks_mut(band * scale * big * 4).enumerate() {
            scope.spawn(move || {
                let mut line = vec![0f32; width * 3];
                for (i, row) in rows.chunks_exact_mut(big * 4).enumerate() {
                    let y = number * band + i / scale;
                    let (start, w) = &weights[i % scale];
                    line.fill(0.0);
                    for (n, w) in w.iter().enumerate() {
                        let from = clamp(y as isize + start + n as isize, height) * width * 3;
                        for (to, value) in line.iter_mut().zip(&missing[from..from + width * 3]) {
                            *to += value * w;
                        }
                    }
                    for (i, pixel) in row.chunks_exact_mut(4).enumerate() {
                        let (start, w) = &weights[i % scale];
                        let mut add = [0f32; 3];
                        for (n, w) in w.iter().enumerate() {
                            let from = clamp((i / scale) as isize + start + n as isize, width) * 3;
                            for (add, value) in add.iter_mut().zip(&line[from..from + 3]) {
                                *add += value * w;
                            }
                        }
                        for (value, add) in pixel.iter_mut().zip(add) {
                            *value = (f32::from(*value) + add).round() as u8;
                        }
                    }
                }
            });
        }
    });
    job.check()
}

#[cfg(test)]
#[path = "effort_tests.rs"]
mod tests;
