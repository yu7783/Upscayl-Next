//! Looks at the decoded frames before the GPU gets them: where a scene is cut,
//! which mixture of the model family a scene gets and which parts of a frame
//! differ from the frame before. It runs beside the decoder, so the GPU does not
//! wait for it, and depends only on the frames, so a resumed video gets the
//! same answers.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use upn_engine::upscale::Rect;

use crate::content;
use crate::effort::{DRAWN_SCENE, WHOLE};
use crate::family::{Members, Mix};
use crate::jobs::lock;

/// Side of the blocks whose changes are followed.
const CELL: usize = 16;
/// Frames that are read ahead to tell a flash from a cut and to judge a scene.
const LOOKAHEAD: usize = 7;
/// The frames of a new scene that are looked at, counted from its first.
const JUDGED: [usize; 4] = [0, 3, 5, 7];
const THUMB_W: usize = 32;
const THUMB_H: usize = 18;
/// Mean difference of two thumbnails above which a frame may start a scene.
const CUT: f32 = 18.0;
/// A thumbnail whose brightness varies no more than this shows nothing.
const FLAT: i32 = 12;
/// Noise mode: a block is the same when no channel moved further than this...
const NOISE_PEAK: u8 = 16;
/// ...and they moved no further than this on average.
const NOISE_MEAN: u32 = 2;
/// Noise mode computes every block again at least this often...
const REFRESH: u64 = 60;
/// ...in squares of this many blocks, a few per frame.
const REFRESH_SIDE: usize = 8;
/// What one tile of a part costs besides its pixels, counted in pixels of the
/// model's work: about 2 ms of copies and submissions on a GTX 1660 SUPER.
const TILE_OVERHEAD: u64 = 16_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Differential {
    #[default]
    Off,
    Exact,
    Noise,
}

impl Differential {
    /// The setting of the request; anything unknown is "exact".
    pub fn of(setting: &str) -> Differential {
        match setting {
            "off" => Differential::Off,
            "noise" => Differential::Noise,
            _ => Differential::Exact,
        }
    }
}

/// What to do with one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Order {
    pub mix: Mix,
    /// The scene is a drawn one, in which the anime model takes part.
    pub drawn: bool,
    /// The parts to compute, in input pixels; none for all of the frame.
    pub changed: Option<Vec<Rect>>,
}

/// What the whole video was made of.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tally {
    /// Frames, and the sum of what they were made of, each frame being
    /// `4 * WHOLE` (quarters of the family times the parts of the anime model).
    pub frames: u64,
    pub real: u64,
    pub anime: u64,
    /// Input pixels of the frames that were upscaled, and how many of them were
    /// taken from the frame before.
    pub pixels: u64,
    pub reused: u64,
}

#[derive(Debug, Clone)]
pub struct Setup {
    pub size: (u32, u32),
    /// Frames per segment.
    pub per: u64,
    /// Finished segments, which are only looked at.
    pub done: BTreeSet<u64>,
    pub differential: Differential,
    /// How far a changed pixel changes the result, in input pixels.
    pub reach: u32,
    /// Set for the automatic mixture.
    pub members: Option<Arc<Members>>,
    /// The weight of the anime model in drawn scenes, of `WHOLE`; 0 = none.
    pub anime: u16,
    /// The other scenes are restored, so drawn ones are told apart even
    /// without the anime model.
    pub restore: bool,
}

/// A small copy of a frame: the mean colour of 32x18 areas.
#[derive(Clone)]
struct Thumb(Vec<[u8; 3]>);

impl Thumb {
    fn new(frame: &[u8], (width, height): (usize, usize)) -> Thumb {
        let mut sums = vec![[0u32; 4]; THUMB_W * THUMB_H];
        for y in (0..height).step_by(4) {
            let row = &frame[y * width * 4..][..width * 4];
            let top = y * THUMB_H / height * THUMB_W;
            for x in (0..width).step_by(4) {
                let sum = &mut sums[top + x * THUMB_W / width];
                for c in 0..3 {
                    sum[c] += u32::from(row[x * 4 + c]);
                }
                sum[3] += 1;
            }
        }
        // Pictures smaller than the thumbnail leave areas empty.
        let mean = |s: [u32; 4]| [0, 1, 2].map(|c| (s[c] / s[3].max(1)) as u8);
        Thumb(sums.into_iter().map(mean).collect())
    }

    fn difference(&self, other: &Thumb) -> f32 {
        let sum: u32 = self
            .0
            .iter()
            .zip(&other.0)
            .map(|(a, b)| (0..3).map(|c| u32::from(a[c].abs_diff(b[c]))).sum::<u32>())
            .sum();
        sum as f32 / (self.0.len() * 3) as f32
    }

    fn flat(&self) -> bool {
        let luma = |p: &[u8; 3]| (2 * i32::from(p[0]) + 5 * i32::from(p[1]) + i32::from(p[2])) / 8;
        let low = self.0.iter().map(luma).min().unwrap_or(0);
        let high = self.0.iter().map(luma).max().unwrap_or(0);
        high - low <= FLAT
    }
}

/// Finds the frames that start a scene.
#[derive(Default)]
struct Cuts {
    /// The last frame that was no flash.
    last: Option<Thumb>,
    /// The differences of the last frames without a cut.
    recent: VecDeque<f32>,
    /// The last frame showed nothing, as between two faded scenes.
    blank: bool,
}

impl Cuts {
    /// Whether `now` starts a scene. A flash does not: the picture from before
    /// comes back within the frames of `ahead`. The first frame after a blank
    /// one does, because nobody sees the mixture change there.
    fn starts<'a>(&mut self, now: &Thumb, ahead: impl Iterator<Item = &'a Thumb>) -> bool {
        let Some(last) = &self.last else {
            self.blank = now.flat();
            self.last = Some(now.clone());
            return true;
        };
        let change = last.difference(now);
        let usual = self.recent.iter().sum::<f32>() / self.recent.len().max(1) as f32;
        // Fast motion changes a lot from every frame to the next.
        let cut = change > CUT && change > 2.5 * usual + 6.0;
        if cut {
            let back = (change * 0.4).max(8.0);
            let mut ahead = ahead;
            if ahead.any(|later| last.difference(later) < back) {
                return false;
            }
            self.recent.clear();
        } else {
            if self.recent.len() == 8 {
                self.recent.pop_front();
            }
            self.recent.push_back(change);
        }
        let emerged = self.blank && !now.flat();
        self.blank = now.flat();
        self.last = Some(now.clone());
        cut || emerged
    }
}

/// Which blocks of a frame are set.
#[derive(Clone)]
struct Mask {
    columns: usize,
    rows: usize,
    set: Vec<bool>,
}

impl Mask {
    fn new(columns: usize, rows: usize) -> Mask {
        Mask {
            columns,
            rows,
            set: vec![false; columns * rows],
        }
    }

    /// Set every block within `by` blocks of a set one.
    fn grown(&self, by: usize) -> Mask {
        let mut grown = Mask::new(self.columns, self.rows);
        for y in 0..self.rows {
            for x in 0..self.columns {
                if !self.set[y * self.columns + x] {
                    continue;
                }
                for row in y.saturating_sub(by)..(y + by + 1).min(self.rows) {
                    let from = row * self.columns + x.saturating_sub(by);
                    let to = row * self.columns + (x + by + 1).min(self.columns);
                    grown.set[from..to].fill(true);
                }
            }
        }
        grown
    }

    /// Set whole squares of `side` blocks where any block is set.
    fn coarse(&self, side: usize) -> Mask {
        let mut coarse = Mask::new(self.columns, self.rows);
        for y in 0..self.rows {
            for x in 0..self.columns {
                if !self.set[y * self.columns + x] {
                    continue;
                }
                let (left, top) = (x / side * side, y / side * side);
                for row in top..(top + side).min(self.rows) {
                    let from = row * self.columns + left;
                    let to = row * self.columns + (left + side).min(self.columns);
                    coarse.set[from..to].fill(true);
                }
            }
        }
        coarse
    }

    /// The set blocks as rectangles of pixels: runs of a row, joined downwards.
    fn rects(&self, (width, height): (usize, usize)) -> Vec<Rect> {
        // In blocks: left, right, top, bottom.
        let mut done: Vec<[usize; 4]> = Vec::new();
        let mut open: Vec<[usize; 4]> = Vec::new();
        for y in 0..self.rows {
            let row = &self.set[y * self.columns..][..self.columns];
            let mut next = Vec::new();
            let mut x = 0;
            while x < self.columns {
                if !row[x] {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < self.columns && row[x] {
                    x += 1;
                }
                let above = open.iter().position(|r| r[0] == left && r[1] == x);
                let top = above.map_or(y, |at| open.swap_remove(at)[2]);
                next.push([left, x, top, y + 1]);
            }
            done.append(&mut open);
            open = next;
        }
        done.append(&mut open);
        done.into_iter()
            .map(|[left, right, top, bottom]| {
                let (x, y) = (left * CELL, top * CELL);
                Rect {
                    x: x as u32,
                    y: y as u32,
                    width: ((right * CELL).min(width) - x) as u32,
                    height: ((bottom * CELL).min(height) - y) as u32,
                }
            })
            .collect()
    }
}

/// About what `Upscaler::run_parts` costs, in pixels of the model's work.
fn cost(parts: &[Rect], reach: u32) -> u64 {
    parts
        .iter()
        .map(|part| {
            [64u32, 128, 256]
                .iter()
                .map(|&tile| {
                    let side = u64::from(tile + 2 * reach);
                    u64::from(part.width.div_ceil(tile))
                        * u64::from(part.height.div_ceil(tile))
                        * (side * side + TILE_OVERHEAD)
                })
                .min()
                .unwrap_or(0)
        })
        .sum()
}

/// The parts to compute for the changed blocks, or none when computing all of
/// the frame is about as cheap.
fn parts(changed: &Mask, size: (usize, usize), reach: u32) -> Option<Vec<Rect>> {
    let set = changed.set.iter().filter(|&&s| s).count();
    if set * 5 > changed.set.len() * 3 {
        return None;
    }
    let full = u64::from(size.0 as u32 + 2 * reach) * u64::from(size.1 as u32 + 2 * reach);
    // Scattered blocks are cheaper as fewer, larger parts.
    [1, 4, 8]
        .iter()
        .map(|&side| changed.coarse(side).rects(size))
        .map(|rects| (cost(&rects, reach), rects))
        .min_by_key(|(cost, _)| *cost)
        // A pixel of a part also costs a little more than one of a whole frame.
        .filter(|(cost, _)| cost * 10 < full * 7)
        .map(|(_, rects)| rects)
}

/// Whether two blocks count as the same in noise mode.
fn close(a: &[u8], b: &[u8], sum: &mut u32) -> bool {
    let mut peak = 0;
    for (&a, &b) in a.iter().zip(b) {
        let difference = a.abs_diff(b);
        peak = peak.max(difference);
        *sum += u32::from(difference);
    }
    peak <= NOISE_PEAK
}

/// What the differential processing remembers between frames.
#[derive(Default)]
struct Memory {
    /// Every block holds the input that its change was last followed for.
    frame: Vec<u8>,
}

impl Memory {
    /// The blocks of `frame` that have changed, which are remembered.
    fn changes(&mut self, frame: &[u8], (width, height): (usize, usize), noise: bool) -> Mask {
        let mut changed = Mask::new(width.div_ceil(CELL), height.div_ceil(CELL));
        for cy in 0..changed.rows {
            for cx in 0..changed.columns {
                let left = cx * CELL * 4;
                let right = ((cx + 1) * CELL).min(width) * 4;
                let rows = cy * CELL..((cy + 1) * CELL).min(height);
                let line = |y: usize| y * width * 4 + left..y * width * 4 + right;
                let same = if noise {
                    let mut sum = 0;
                    let near = rows
                        .clone()
                        .all(|y| close(&frame[line(y)], &self.frame[line(y)], &mut sum));
                    // Alpha is the same in all frames, so three channels count.
                    near && sum <= NOISE_MEAN * ((right - left) / 4 * rows.len() * 3) as u32
                } else {
                    rows.clone().all(|y| frame[line(y)] == self.frame[line(y)])
                };
                if !same {
                    changed.set[cy * changed.columns + cx] = true;
                    self.remember(frame, width, height, cx, cy);
                }
            }
        }
        changed
    }

    fn remember(&mut self, frame: &[u8], width: usize, height: usize, cx: usize, cy: usize) {
        let right = ((cx + 1) * CELL).min(width);
        for y in cy * CELL..((cy + 1) * CELL).min(height) {
            let line = (y * width + cx * CELL) * 4..(y * width + right) * 4;
            self.frame[line.clone()].copy_from_slice(&frame[line]);
        }
    }

    /// Add the squares whose turn it is in this frame of the segment.
    fn refresh(&mut self, frame: &[u8], (width, height): (usize, usize), n: u64, mask: &mut Mask) {
        let across = mask.columns.div_ceil(REFRESH_SIDE);
        let down = mask.rows.div_ceil(REFRESH_SIDE);
        for tile in 0..across * down {
            if tile as u64 % REFRESH != n % REFRESH {
                continue;
            }
            let (left, top) = (tile % across * REFRESH_SIDE, tile / across * REFRESH_SIDE);
            for cy in top..(top + REFRESH_SIDE).min(mask.rows) {
                for cx in left..(left + REFRESH_SIDE).min(mask.columns) {
                    mask.set[cy * mask.columns + cx] = true;
                    self.remember(frame, width, height, cx, cy);
                }
            }
        }
    }
}

/// Reads ahead of the frame it hands out and decides what to do with it.
pub struct Director {
    setup: Setup,
    ahead: VecDeque<(Vec<u8>, Thumb)>,
    spare: Vec<Vec<u8>>,
    ended: bool,
    /// Frames handed out.
    index: u64,
    cuts: Cuts,
    mix: Mix,
    drawn: bool,
    memory: Memory,
    tally: Arc<Mutex<Tally>>,
}

impl Director {
    /// Stands in while the real one is at work.
    pub fn idle() -> Director {
        let setup = Setup {
            size: (0, 0),
            per: 1,
            done: BTreeSet::new(),
            differential: Differential::Off,
            reach: 0,
            members: None,
            anime: 0,
            restore: false,
        };
        Director::new(setup, Arc::default())
    }

    pub fn new(setup: Setup, tally: Arc<Mutex<Tally>>) -> Director {
        Director {
            setup,
            ahead: VecDeque::new(),
            spare: Vec::new(),
            ended: false,
            index: 0,
            cuts: Cuts::default(),
            mix: Mix::default(),
            drawn: false,
            memory: Memory::default(),
            tally,
        }
    }

    /// Whether drawn scenes are treated in their own way.
    fn tells_drawn(&self) -> bool {
        self.setup.anime > 0 || self.setup.restore
    }

    /// Whether anything needs to know the scenes.
    fn watches_scenes(&self) -> bool {
        self.setup.members.is_some()
            || self.tells_drawn()
            || self.setup.differential == Differential::Noise
    }

    /// Whether the frame of this number belongs to a finished segment.
    pub fn finished(&self, index: u64) -> bool {
        self.setup
            .done
            .contains(&(index / self.setup.per.max(1) + 1))
    }

    /// Put the next frame into `frame` and give its number in the video and
    /// what to do with it; none after the last one. `read` fills a buffer with
    /// the next decoded frame.
    pub fn next<E>(
        &mut self,
        frame: &mut [u8],
        read: &mut dyn FnMut(&mut [u8]) -> Result<bool, E>,
    ) -> Result<Option<(u64, Order)>, E> {
        let size = (self.setup.size.0 as usize, self.setup.size.1 as usize);
        let scenes = self.watches_scenes();
        let wanted = if scenes { LOOKAHEAD + 1 } else { 0 };
        while !self.ended && self.ahead.len() < wanted {
            let mut buffer = self.spare.pop().unwrap_or_default();
            buffer.resize(frame.len(), 0);
            if read(&mut buffer)? {
                let thumb = Thumb::new(&buffer, size);
                self.ahead.push_back((buffer, thumb));
            } else {
                self.ended = true;
            }
        }
        let mut starts = false;
        if scenes {
            let Some((buffer, thumb)) = self.ahead.pop_front() else {
                return Ok(None);
            };
            starts = self.cuts.starts(&thumb, self.ahead.iter().map(|(_, t)| t));
            if starts {
                self.judge(&buffer, &thumb);
            }
            frame.copy_from_slice(&buffer);
            self.spare.push(buffer);
        } else if !read(frame)? {
            return Ok(None);
        }
        let index = self.index;
        self.index += 1;
        Ok(Some((index, self.order(index, frame, starts))))
    }

    /// The mixture of the scene that starts with `first`, and whether it is
    /// drawn.
    fn judge(&mut self, first: &[u8], thumb: &Thumb) {
        if self.setup.members.is_none() && !self.tells_drawn() {
            return;
        }
        let (width, height) = self.setup.size;
        let mut sum = content::Shares {
            real: 0.0,
            anime: 0.0,
            text: 0.0,
        };
        let mut count = 0.0;
        let mut before = thumb;
        let frames = std::iter::once((first, thumb))
            .chain(self.ahead.iter().map(|(f, t)| (f.as_slice(), t)));
        for (at, (frame, thumb)) in frames.enumerate() {
            // Not into the scene after this one.
            if before.difference(thumb) > CUT * 1.5 {
                break;
            }
            before = thumb;
            if JUDGED.contains(&at) && !thumb.flat() {
                let shares = content::look(frame, width, height);
                sum.real += shares.real;
                sum.anime += shares.anime;
                sum.text += shares.text;
                count += 1.0;
            }
        }
        // Nothing to see: the mixture stays.
        if count > 0.0 {
            sum.real /= count;
            sum.anime /= count;
            sum.text /= count;
            if let Some(members) = &self.setup.members {
                self.mix = Mix::from_shares(&sum, members);
            }
            self.drawn = self.tells_drawn() && sum.anime >= DRAWN_SCENE;
        }
    }

    fn order(&mut self, index: u64, frame: &[u8], starts: bool) -> Order {
        let (mix, drawn) = (self.mix, self.drawn);
        let per = self.setup.per.max(1);
        let mut tally = lock(&self.tally);
        tally.frames += 1;
        let second = u64::from(if drawn { self.setup.anime } else { 0 });
        let family = u64::from(WHOLE) - second;
        tally.real += u64::from(mix.real) * family;
        tally.anime += u64::from(mix.anime) * family + 4 * second;
        let whole = Order {
            mix,
            drawn,
            changed: None,
        };
        if self.finished(index) {
            return whole;
        }
        let size = (self.setup.size.0 as usize, self.setup.size.1 as usize);
        let pixels = u64::from(self.setup.size.0) * u64::from(self.setup.size.1);
        tally.pixels += pixels;
        drop(tally);
        if self.setup.differential == Differential::Off {
            return whole;
        }
        let noise = self.setup.differential == Differential::Noise;
        let n = index % per;
        // The result of the frame before is of no use after a new start: a
        // segment (which a resumed job may begin with) or a scene. The mixture
        // only changes with a scene.
        let changed = if n == 0 || starts || self.memory.frame.len() != frame.len() {
            self.memory.frame.clear();
            self.memory.frame.extend_from_slice(frame);
            None
        } else {
            let moved = self.memory.changes(frame, size, noise);
            let by = (self.setup.reach as usize).div_ceil(CELL);
            let mut compute = moved.grown(by);
            if noise {
                self.memory.refresh(frame, size, n, &mut compute);
            }
            let found = parts(&compute, size, self.setup.reach);
            if found.is_none() && noise {
                // All is computed from this frame.
                self.memory.frame.copy_from_slice(frame);
            }
            found
        };
        if let Some(rects) = &changed {
            let area: u64 = rects
                .iter()
                .map(|r| u64::from(r.width) * u64::from(r.height))
                .sum();
            lock(&self.tally).reused += pixels.saturating_sub(area);
        }
        Order { changed, ..whole }
    }
}

#[cfg(test)]
mod tests;
