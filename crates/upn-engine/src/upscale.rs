//! Upscales images, in tiles where the GPU cannot hold everything. Only the
//! tile at hand lies in GPU buffers: the pictures stay in the caller's memory.

use std::rc::Rc;

use crate::gpu::{Buffer, Gpu};
use crate::graph::Graph;
use crate::runner::{Model, Plan};
use crate::{Error, Result};
use tile::Image;

mod tile;

/// Padding of models that see further than `MAX_PADDING`. The others get all the
/// context they can use, so their tiles have no seams at all.
const USUAL_PADDING: u32 = 16;
const MAX_PADDING: u32 = 32;
const SMALLEST_TILE: u32 = 32;
/// Tile sizes of `run_parts`. Parts have any size, but creating a plan is slow,
/// so only these few ever get one.
const PART_TILES: [u32; 3] = [64, 128, 256];
/// What the copies of a tile cost, counted in pixels of the model's work.
const TILE_OVERHEAD: u64 = 4096;

/// A rectangle of an image, in input pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

pub struct Upscaler {
    gpu: Gpu,
    model: Rc<Model>,
    plan: Option<Plan>,
    /// Plans of `run_parts`, at most one for each size of `PART_TILES`.
    part_plans: Vec<Plan>,
    input: Option<Buffer>,
    output: Option<Buffer>,
    /// GPU time of the last image, if the GPU can measure it.
    image_seconds: Option<f64>,
    /// Input pixels around a tile that only serve as context.
    pub padding: u32,
}

/// How an image is divided: size of the plan and the origins of the tiles.
#[derive(Debug, PartialEq)]
struct Tiles {
    /// Size of the area that a tile contributes.
    core: [u32; 2],
    /// `core` plus padding on both sides, rounded up for the model.
    plan: [u32; 2],
    columns: Vec<u32>,
    rows: Vec<u32>,
}

impl Tiles {
    fn new(width: u32, height: u32, tile: u32, padding: u32, align: u32) -> Tiles {
        // The last tile overlaps its neighbour, so all have the same size. The
        // origins are aligned to keep PixelUnshuffle on the same grid.
        let core = [width.min(tile), height.min(tile)];
        let starts = |length: u32, core: u32| -> Vec<u32> {
            let count = length.div_ceil(core);
            (0..count).map(|i| (i * core).min(length - core)).collect()
        };
        let plan = core.map(|size| (size + 2 * padding).next_multiple_of(align));
        Tiles {
            core,
            plan,
            columns: starts(width, core[0]),
            rows: starts(height, core[1]),
        }
    }
}

impl Upscaler {
    pub fn new(gpu: &Gpu, model: Rc<Model>) -> Upscaler {
        let radius = model.graph.receptive_radius();
        let padding = if radius <= MAX_PADDING {
            radius
        } else {
            USUAL_PADDING
        };
        Upscaler {
            gpu: gpu.clone(),
            plan: None,
            part_plans: Vec::new(),
            input: None,
            output: None,
            image_seconds: None,
            // Even, so that PixelUnshuffle starts at the same pixels everywhere.
            padding: padding.next_multiple_of(model.graph.align),
            model,
        }
    }

    pub fn model(&self) -> &Rc<Model> {
        &self.model
    }

    /// Replace the weights of the model by those of a graph of the same shape.
    /// It costs only the copy. Also changes other upscalers of the same model.
    pub fn set_weights(&mut self, graph: &Graph) -> Result<()> {
        self.model.set_weights(graph)
    }

    /// The largest tile that leaves room for the rest of the system.
    pub fn default_tile(&self, width: u32, height: u32) -> Result<u32> {
        let info = &self.gpu.info;
        let local = info
            .heaps
            .iter()
            .filter(|(_, local)| *local)
            .map(|&(bytes, _)| bytes)
            .max()
            .unwrap_or(0);
        // Integrated GPUs often report a small local heap next to a big one.
        let all: u64 = info.heaps.iter().map(|&(bytes, _)| bytes).sum();
        let budget = match info.kind {
            crate::gpu::GpuKind::Discrete => local / 2,
            _ => all / 3,
        };
        let limit = info.max_buffer_range.min(info.max_allocation);
        let mut tile = width.max(height).next_multiple_of(SMALLEST_TILE);
        loop {
            let [w, h] = Tiles::new(width, height, tile, self.padding, self.model.graph.align).plan;
            let (all, largest) = self.model.memory(w, h)?;
            if (all <= budget && largest <= limit) || tile <= SMALLEST_TILE {
                return Ok(tile);
            }
            tile = (tile / 2).next_multiple_of(SMALLEST_TILE);
        }
    }

    /// Upscale an RGBA image; the alpha channel of the result is opaque.
    /// `tile` 0 picks a size. Retries with smaller tiles when memory runs out.
    pub fn run(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Vec<u8>> {
        check_size(rgba, width, height)?;
        let scale = self.model.graph.scale as usize;
        let mut result = vec![0; rgba.len() * scale * scale];
        self.upscale(rgba, width, height, tile, progress, &mut result)?;
        Ok(result)
    }

    /// Like `run`, but into a buffer of the caller, which must have exactly the
    /// size of the result. For many images in a row, such as video frames.
    /// After an error the buffer may hold a part of the result.
    pub fn run_into(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        self.check_output(rgba, into)?;
        self.upscale(rgba, width, height, tile, progress, into)
    }

    /// Compute only some parts of the result, such as the visible part of a
    /// preview or what changed since the last video frame. `into` is the whole
    /// result as for `run_into`; only the pixels of `parts`, which are given in
    /// input pixels, are written. If the model sees no further than `padding`,
    /// they are the same as those of a whole image in one tile.
    pub fn run_parts(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        parts: &[Rect],
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        self.check_output(rgba, into)?;
        check_size(rgba, width, height)?;
        let inside = |p: &Rect| {
            u64::from(p.x) + u64::from(p.width) <= u64::from(width)
                && u64::from(p.y) + u64::from(p.height) <= u64::from(height)
        };
        if !parts.iter().all(inside) {
            return Err(Error::Unsupported("a part outside of the image".into()));
        }
        let mut largest = PART_TILES.len() - 1;
        loop {
            let sizes = &PART_TILES[..=largest];
            match self.run_part_tiles(rgba, [width, height], parts, sizes, progress, into) {
                Err(Error::OutOfMemory) => {
                    // The plan of whole images may be what takes the memory.
                    let had_plan = self.plan.is_some();
                    self.release();
                    if !had_plan {
                        largest = largest.checked_sub(1).ok_or(Error::OutOfMemory)?;
                    }
                }
                result => return result,
            }
        }
    }

    fn check_output(&self, rgba: &[u8], into: &[u8]) -> Result<()> {
        let scale = u64::from(self.model.graph.scale);
        if into.len() as u64 != rgba.len() as u64 * scale * scale {
            return Err(Error::Unsupported("the size of the output buffer".into()));
        }
        Ok(())
    }

    /// Free what can be made again: the work buffers and plans, not the weights
    /// or the pipelines. The next run makes them anew.
    pub fn release(&mut self) {
        self.plan = None;
        self.part_plans.clear();
        self.input = None;
        self.output = None;
    }

    /// Whether there is anything that `release` would free.
    pub fn allocated(&self) -> bool {
        self.plan.is_some() || !self.part_plans.is_empty() || self.input.is_some()
    }

    fn upscale(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        let mut tile = match tile {
            0 => self.default_tile(width, height)?,
            // Even origins keep the grid of the model.
            size => size.max(SMALLEST_TILE).next_multiple_of(SMALLEST_TILE),
        };
        loop {
            match self.run_tiles(rgba, width, height, tile, progress, into) {
                Err(Error::OutOfMemory) if tile > SMALLEST_TILE => {
                    self.release();
                    let used = tile.min(width.max(height));
                    tile = (used / 2)
                        .max(SMALLEST_TILE)
                        .next_multiple_of(SMALLEST_TILE);
                }
                result => return result,
            }
        }
    }

    /// Make the buffers large enough for tiles of `core` pixels in plans of
    /// `plan` pixels.
    fn reserve(&mut self, size: [u32; 2], plan: [u32; 2], core: [u32; 2]) -> Result<()> {
        let pixels = |w: u32, h: u32| u64::from(w) * u64::from(h) * 4;
        let scale = self.model.graph.scale;
        let input_bytes = pixels(size[0].min(plan[0]), size[1].min(plan[1]));
        let output_bytes = pixels(size[0].min(core[0]), size[1].min(core[1]));
        let output_bytes = output_bytes * u64::from(scale * scale);
        let fits =
            |buffer: &Option<Buffer>, bytes| buffer.as_ref().is_some_and(|b| b.bytes >= bytes);
        if !fits(&self.input, input_bytes) {
            self.input = None;
            self.input = Some(self.gpu.upload_buffer(input_bytes)?);
        }
        if !fits(&self.output, output_bytes) {
            self.output = None;
            self.output = Some(self.gpu.download_buffer(output_bytes)?);
        }
        Ok(())
    }

    fn run_tiles(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        // Before anything is written that the GPU may still read.
        self.gpu.check()?;
        check_size(rgba, width, height)?;
        let tiles = Tiles::new(width, height, tile, self.padding, self.model.graph.align);
        self.reserve([width, height], tiles.plan, tiles.core)?;
        let [w, h] = tiles.plan;
        if !self
            .plan
            .as_ref()
            .is_some_and(|plan| (plan.width, plan.height) == (w, h))
        {
            self.plan = None;
            self.plan = Some(Plan::new(&self.model, w, h)?);
        }
        let (Some(input), Some(output), Some(plan)) =
            (&mut self.input, &mut self.output, &mut self.plan)
        else {
            unreachable!("all were created above");
        };

        let image = Image {
            rgba,
            size: [width, height],
            padding: self.padding,
            scale: self.model.graph.scale,
        };
        let count = (tiles.columns.len() * tiles.rows.len()) as f32;
        let mut done = 0.0;
        let mut seconds = Some(0.0);
        for &y in &tiles.rows {
            for &x in &tiles.columns {
                let keep = Rect {
                    x,
                    y,
                    width: tiles.core[0],
                    height: tiles.core[1],
                };
                let part = image.tile(plan, input, output, [x, y], keep, into, &mut |share| {
                    progress((done + share) / count)
                })?;
                seconds = seconds.zip(part).map(|(a, b)| a + b);
                done += 1.0;
                if !progress(done / count) {
                    return Err(Error::Stopped);
                }
            }
        }
        self.image_seconds = seconds;
        Ok(())
    }

    fn run_part_tiles(
        &mut self,
        rgba: &[u8],
        size: [u32; 2],
        parts: &[Rect],
        sizes: &[u32],
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        self.gpu.check()?;
        let (padding, align) = (self.padding, self.model.graph.align);
        let plan_side = |tile: u32| (tile + 2 * padding).next_multiple_of(align);
        // Origins on the grid of the model, as in a whole image in one tile.
        let start = |from: u32| from - from % align;
        let parts = parts.iter().filter(|p| p.width > 0 && p.height > 0);
        // For every part the tile size that means the least work.
        let jobs: Vec<(Rect, u32)> = parts
            .map(|&part| {
                let cost = |&tile: &u32| {
                    let tiles = |from: u32, length: u32| {
                        u64::from((from - start(from) + length).div_ceil(tile))
                    };
                    let side = u64::from(plan_side(tile));
                    tiles(part.x, part.width)
                        * tiles(part.y, part.height)
                        * (side * side + TILE_OVERHEAD)
                };
                let tile = sizes.iter().copied().min_by_key(cost);
                (part, tile.expect("there is a size"))
            })
            .collect();
        let count: u32 = jobs
            .iter()
            .map(|&(p, tile)| {
                (p.x - start(p.x) + p.width).div_ceil(tile)
                    * (p.y - start(p.y) + p.height).div_ceil(tile)
            })
            .sum();
        let mut done = 0.0;
        let mut seconds = Some(0.0);
        for (part, tile) in jobs {
            let side = plan_side(tile);
            self.reserve(size, [side; 2], [tile; 2])?;
            let index = match self.part_plans.iter().position(|p| p.width == side) {
                Some(index) => index,
                None => {
                    self.part_plans.push(Plan::new(&self.model, side, side)?);
                    self.part_plans.len() - 1
                }
            };
            let (Some(input), Some(output)) = (&mut self.input, &mut self.output) else {
                unreachable!("both were created above");
            };
            let plan = &mut self.part_plans[index];
            let image = Image {
                rgba,
                size,
                padding,
                scale: self.model.graph.scale,
            };
            for y in (start(part.y)..part.y + part.height).step_by(tile as usize) {
                for x in (start(part.x)..part.x + part.width).step_by(tile as usize) {
                    let (left, top) = (x.max(part.x), y.max(part.y));
                    let keep = Rect {
                        x: left,
                        y: top,
                        width: (x + tile).min(part.x + part.width) - left,
                        height: (y + tile).min(part.y + part.height) - top,
                    };
                    let time =
                        image.tile(plan, input, output, [x, y], keep, into, &mut |share| {
                            progress((done + share) / count as f32)
                        })?;
                    seconds = seconds.zip(time).map(|(a, b)| a + b);
                    done += 1.0;
                    if !progress(done / count as f32) {
                        return Err(Error::Stopped);
                    }
                }
            }
        }
        self.image_seconds = seconds;
        Ok(())
    }

    /// GPU time of the last successful image or `run_parts` in seconds, with
    /// all tiles and the copies to and from them.
    pub fn image_seconds(&self) -> Option<f64> {
        self.image_seconds
    }

    /// GPU time of the last tile of a whole image in seconds: (all steps,
    /// longest step).
    pub fn seconds(&self) -> Option<(f64, f64)> {
        self.plan.as_ref()?.seconds()
    }
}

fn check_size(rgba: &[u8], width: u32, height: u32) -> Result<()> {
    let bytes = u64::from(width) * u64::from(height) * 4;
    if bytes == 0 || rgba.len() as u64 != bytes {
        return Err(Error::Unsupported("the size of the image".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::gpu::tests::{inject, inject_submit, open};
    use crate::runner::Tuning;
    use crate::synthetic;

    #[test]
    fn an_upscaler_leaves_a_stopped_device_alone() {
        let gpu = open();
        let graph = Graph::new(&synthetic::compact(8, 2, 2)).unwrap();
        let model = Model::new(&gpu, graph, Tuning::default()).unwrap();
        let mut upscaler = Upscaler::new(&gpu, model);
        let mut run = |value| upscaler.run(&[value; 40 * 24 * 4], 40, 24, 0, &mut |_| true);
        run(128).unwrap();
        inject(&gpu, &[vk::Result::TIMEOUT]);
        for value in [128, 7] {
            let error = run(value).unwrap_err();
            assert_eq!(error.place(), Some("loading a tile"), "{error:?}");
        }
        // The GPU may still read the input, so the last picture is not in it.
        let input = upscaler.input.as_mut().unwrap().as_mut_slice();
        assert!(input[..40 * 24 * 4].iter().all(|&byte| byte == 128));
        let all = Rect {
            x: 0,
            y: 0,
            width: 40,
            height: 24,
        };
        let mut into = vec![0; 80 * 48 * 4];
        let error = upscaler
            .run_parts(&[7; 40 * 24 * 4], 40, 24, &[all], &mut |_| true, &mut into)
            .unwrap_err();
        assert_eq!(error.place(), Some("loading a tile"), "{error:?}");
        let input = upscaler.input.as_mut().unwrap().as_mut_slice();
        assert!(input[..40 * 24 * 4].iter().all(|&byte| byte == 128));
    }

    #[test]
    fn memory_that_runs_out_once_changes_nothing() {
        let gpu = open();
        let graph = Graph::new(&synthetic::compact(8, 2, 2)).unwrap();
        let model = Model::new(&gpu, graph, Tuning::default()).unwrap();
        let mut upscaler = Upscaler::new(&gpu, model);
        let image: Vec<u8> = (0..70 * 40 * 4).map(|i| (i % 251) as u8).collect();
        let expected = upscaler.run(&image, 70, 40, 0, &mut |_| true).unwrap();
        let oom = vk::Result::ERROR_OUT_OF_DEVICE_MEMORY;
        inject_submit(&gpu, oom);
        let retried = upscaler.run(&image, 70, 40, 0, &mut |_| true).unwrap();
        assert!(retried == expected);
        let all = Rect {
            x: 0,
            y: 0,
            width: 70,
            height: 40,
        };
        let mut into = vec![0; expected.len()];
        inject_submit(&gpu, oom);
        upscaler
            .run_parts(&image, 70, 40, &[all], &mut |_| true, &mut into)
            .unwrap();
        assert!(into == expected);
    }

    #[test]
    fn a_caller_buffer_gets_the_same_result() {
        let gpu = open();
        let graph = Graph::new(&synthetic::compact(8, 2, 2)).unwrap();
        let model = Model::new(&gpu, graph, Tuning::default()).unwrap();
        let mut upscaler = Upscaler::new(&gpu, model);
        let image: Vec<u8> = (0..70 * 40 * 4).map(|i| (i % 251) as u8).collect();
        let expected = upscaler.run(&image, 70, 40, 32, &mut |_| true).unwrap();
        let mut output = vec![0; expected.len()];
        upscaler
            .run_into(&image, 70, 40, 32, &mut |_| true, &mut output)
            .unwrap();
        assert!(output == expected);
        let short = &mut output[4..];
        let result = upscaler.run_into(&image, 70, 40, 32, &mut |_| true, short);
        assert!(matches!(result, Err(Error::Unsupported(_))), "{result:?}");
    }

    /// The plans of an upscaler take the new weights without being made again.
    #[test]
    fn new_weights_give_the_result_of_their_model() {
        let gpu = open();
        let layers = synthetic::compact(8, 2, 2);
        let mut other = layers.clone();
        for layer in &mut other {
            if let crate::ncnn::LayerKind::Convolution(conv) = &mut layer.kind {
                conv.weights.iter_mut().for_each(|w| *w *= -0.5);
                conv.bias.iter_mut().for_each(|b| *b += 0.2);
            }
        }
        let new = |layers| {
            let graph = Graph::new(layers).unwrap();
            Upscaler::new(&gpu, Model::new(&gpu, graph, Tuning::default()).unwrap())
        };
        let image: Vec<u8> = (0..40 * 24 * 4).map(|i| (i % 251) as u8).collect();
        let run = |u: &mut Upscaler| u.run(&image, 40, 24, 0, &mut |_| true).unwrap();
        let (mut first, mut second) = (new(&layers), new(&other));
        let (of_first, of_second) = (run(&mut first), run(&mut second));
        assert!(of_first != of_second);
        first.set_weights(&Graph::new(&other).unwrap()).unwrap();
        assert!(run(&mut first) == of_second);
        first.set_weights(&Graph::new(&layers).unwrap()).unwrap();
        assert!(run(&mut first) == of_first);
        let wider = Graph::new(&synthetic::compact(12, 2, 2)).unwrap();
        assert!(first.set_weights(&wider).is_err());
    }

    #[test]
    fn tiles_cover_the_image() {
        for (width, height, tile) in [(1280, 720, 256), (33, 500, 32), (7, 5, 64), (64, 64, 64)] {
            let tiles = Tiles::new(width, height, tile, 16, 2);
            for (starts, core, length) in [
                (&tiles.columns, tiles.core[0], width),
                (&tiles.rows, tiles.core[1], height),
            ] {
                assert_eq!(starts[0], 0);
                assert_eq!(starts.last().unwrap() + core, length);
                assert!(starts.windows(2).all(|pair| pair[1] <= pair[0] + core));
            }
            assert!(tiles.plan.iter().all(|size| size % 2 == 0));
        }
    }
}
