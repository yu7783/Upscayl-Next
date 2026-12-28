//! What a picture shows: real footage, drawn art or text. Used to suggest and
//! mix models, so it only has to be roughly right, and it says "both" when it
//! cannot tell.
//!
//! Four plain measures, taken from a sample of 64x64 patches:
//! * flat blocks: 8x8 blocks of nearly one value (cel shading, paper, UI)
//! * soft blocks: 8x8 blocks with a small range (grain, texture, soft light)
//! * two tones: the share of the two most common colours (text, screenshots)
//! * hard steps: edges whose change happens between two neighbours (line art)

/// How much of each kind a picture is; they add up to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shares {
    pub real: f32,
    pub anime: f32,
    pub text: f32,
}

impl Shares {
    /// Said for pictures that are too small to judge.
    const UNKNOWN: Shares = Shares {
        real: 0.5,
        anime: 0.5,
        text: 0.0,
    };
}

const PATCH: usize = 64;
/// At most this many patches in each direction.
const PATCHES: usize = 8;
/// Larger pictures are averaged down to about this long side, so that the same
/// scene gives the same answer at any resolution.
const LONG_SIDE: usize = 1600;

#[derive(Default)]
struct Measures {
    blocks: u32,
    flat: u32,
    soft: u32,
    steps: u32,
    hard: u32,
    pixels: u32,
    /// 4 bits per channel.
    colours: Vec<u32>,
}

impl Measures {
    fn add(&mut self, patch: &[[u8; 3]], width: usize, height: usize) {
        let luma: Vec<i32> = patch
            .iter()
            .map(|p| (2 * i32::from(p[0]) + 5 * i32::from(p[1]) + i32::from(p[2])) >> 3)
            .collect();
        for p in patch {
            let key =
                usize::from(p[0] >> 4) << 8 | usize::from(p[1] >> 4) << 4 | usize::from(p[2] >> 4);
            self.colours[key] += 1;
        }
        self.pixels += patch.len() as u32;
        for top in (0..height.saturating_sub(7)).step_by(8) {
            for left in (0..width.saturating_sub(7)).step_by(8) {
                let (mut low, mut high) = (255, 0);
                for y in top..top + 8 {
                    for &v in &luma[y * width + left..y * width + left + 8] {
                        low = low.min(v);
                        high = high.max(v);
                    }
                }
                self.blocks += 1;
                match high - low {
                    0..=5 => self.flat += 1,
                    6..=39 => self.soft += 1,
                    _ => {}
                }
            }
        }
        for row in luma.chunks_exact(width).step_by(2) {
            for five in row.windows(5) {
                let low = five.iter().copied().min().unwrap_or(0);
                let high = five.iter().copied().max().unwrap_or(0);
                if high - low <= 32 {
                    continue;
                }
                let step = five.windows(2).map(|p| (p[1] - p[0]).abs()).max();
                self.steps += 1;
                self.hard += u32::from(step.unwrap_or(0) * 5 > (high - low) * 3);
            }
        }
    }

    fn shares(mut self) -> Shares {
        if self.blocks == 0 {
            return Shares::UNKNOWN;
        }
        let part = |n: u32, of: u32| n as f32 / of.max(1) as f32;
        // 0 below `low`, 1 above `high`, smooth between.
        let ramp = |value: f32, low: f32, high: f32| {
            let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let flat = part(self.flat, self.blocks);
        let soft = part(self.soft, self.blocks);
        let hard = part(self.hard, self.steps);
        self.colours.sort_unstable_by(|a, b| b.cmp(a));
        let two = part(self.colours[0] + self.colours[1], self.pixels);

        let text = ramp(two, 0.68, 0.86) * (1.0 - ramp(soft, 0.1, 0.35)) * ramp(hard, 0.35, 0.7);
        // Flat areas, little soft texture and (more so) crisp lines.
        let anime = ramp(flat, 0.35, 0.65)
            * (1.0 - ramp(soft, 0.08, 0.45))
            * (0.75 + 0.25 * ramp(hard, 0.2, 0.6))
            * (1.0 - text);
        let real = ramp(soft, 0.2, 0.75) * (1.0 - anime) * (1.0 - text);
        // What no measure claims is split between pictures and drawings.
        let unsure = (1.0 - (real + anime + text)).max(0.0);
        let real = real + unsure / 2.0;
        let anime = anime + unsure / 2.0;
        let sum = real + anime + text;
        Shares {
            real: real / sum,
            anime: anime / sum,
            text: text / sum,
        }
    }
}

/// Look at an RGBA picture. Pure and deterministic; a few milliseconds.
pub fn look(rgba: &[u8], width: u32, height: u32) -> Shares {
    let (width, height) = (width as usize, height as usize);
    let size = width.checked_mul(height).and_then(|n| n.checked_mul(4));
    if width < 16 || height < 16 || size != Some(rgba.len()) {
        return Shares::UNKNOWN;
    }
    let factor = (width.max(height) / LONG_SIDE).max(1);
    let (small_width, small_height) = (width / factor, height / factor);
    let (patch_width, patch_height) = (small_width.min(PATCH), small_height.min(PATCH));
    // Evenly spread from edge to edge, without overlap.
    let starts = |size: usize, patch: usize| {
        let count = (size / patch.max(1)).clamp(1, PATCHES);
        (0..count).map(move |i| (size - patch) * i / (count - 1).max(1))
    };
    // Transparent pixels hold anything: they count as white.
    let pixel = |x: usize, y: usize| {
        let mut sum = [0u32; 3];
        for sy in y * factor..(y + 1) * factor {
            let row = &rgba[sy * width * 4..];
            for p in row[x * factor * 4..(x + 1) * factor * 4].chunks_exact(4) {
                let alpha = u32::from(p[3]);
                for (sum, &value) in sum.iter_mut().zip(p) {
                    *sum += (u32::from(value) * alpha + 255 * (255 - alpha)) / 255;
                }
            }
        }
        sum.map(|s| (s / (factor * factor) as u32) as u8)
    };
    let mut measures = Measures {
        colours: vec![0; 4096],
        ..Measures::default()
    };
    let mut patch = Vec::with_capacity(patch_width * patch_height);
    for top in starts(small_height, patch_height) {
        for left in starts(small_width, patch_width) {
            patch.clear();
            for y in top..top + patch_height {
                patch.extend((left..left + patch_width).map(|x| pixel(x, y)));
            }
            measures.add(&patch, patch_width, patch_height);
        }
    }
    measures.shares()
}

pub use request::{handlers, picture_model};

#[path = "content_request.rs"]
mod request;

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
