//! Upscales whole images, in tiles where the GPU cannot hold everything.

use std::rc::Rc;

use crate::gpu::{Buffer, Gpu};
use crate::runner::{Area, Model, Plan};
use crate::{Error, Result};

/// Padding of models that see further than `MAX_PADDING`. The others get all the
/// context they can use, so their tiles have no seams at all.
const USUAL_PADDING: u32 = 16;
const MAX_PADDING: u32 = 32;
const SMALLEST_TILE: u32 = 32;

pub struct Upscaler {
    gpu: Gpu,
    model: Rc<Model>,
    plan: Option<Plan>,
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
        let bytes = self.upscale(rgba, width, height, tile, progress)?;
        let output = self.output.as_mut().expect("filled by `upscale`");
        Ok(output.as_mut_slice()[..bytes].to_vec())
    }

    /// Like `run`, but into a buffer of the caller, which must have exactly the
    /// size of the result. For many images in a row, such as video frames.
    pub fn run_into(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
        into: &mut [u8],
    ) -> Result<()> {
        let scale = u64::from(self.model.graph.scale);
        if into.len() as u64 != rgba.len() as u64 * scale * scale {
            return Err(Error::Unsupported("the size of the output buffer".into()));
        }
        let bytes = self.upscale(rgba, width, height, tile, progress)?;
        let output = self.output.as_mut().expect("filled by `upscale`");
        into.copy_from_slice(&output.as_mut_slice()[..bytes]);
        Ok(())
    }

    /// Fill the output buffer and return the bytes of the result in it.
    fn upscale(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<usize> {
        let mut tile = match tile {
            0 => self.default_tile(width, height)?,
            // Even origins keep the grid of the model.
            size => size.max(SMALLEST_TILE).next_multiple_of(SMALLEST_TILE),
        };
        loop {
            match self.run_tiles(rgba, width, height, tile, progress) {
                Err(Error::OutOfMemory) if tile > SMALLEST_TILE => {
                    self.plan = None;
                    let used = tile.min(width.max(height));
                    tile = (used / 2)
                        .max(SMALLEST_TILE)
                        .next_multiple_of(SMALLEST_TILE);
                }
                result => return result,
            }
        }
    }

    fn run_tiles(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        tile: u32,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<usize> {
        // Before anything is written that the GPU may still read.
        self.gpu.check()?;
        let input_bytes = u64::from(width) * u64::from(height) * 4;
        if input_bytes == 0 || rgba.len() as u64 != input_bytes {
            return Err(Error::Unsupported("the size of the image".into()));
        }
        let scale = self.model.graph.scale;
        let output_bytes = input_bytes * u64::from(scale * scale);
        let tiles = Tiles::new(width, height, tile, self.padding, self.model.graph.align);

        let gpu = self.gpu.clone();
        let fits =
            |buffer: &Option<Buffer>, bytes| buffer.as_ref().is_some_and(|b| b.bytes >= bytes);
        if !fits(&self.input, input_bytes) {
            self.input = None;
            self.input = Some(gpu.upload_buffer(input_bytes)?);
        }
        if !fits(&self.output, output_bytes) {
            self.output = None;
            self.output = Some(gpu.download_buffer(output_bytes)?);
        }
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

        input.as_mut_slice()[..rgba.len()].copy_from_slice(rgba);
        let count = (tiles.columns.len() * tiles.rows.len()) as f32;
        let mut done = 0.0;
        let mut seconds = Some(0.0);
        let mut add = |part: Option<f64>| seconds = seconds.zip(part).map(|(a, b)| a + b);
        for &y in &tiles.rows {
            for &x in &tiles.columns {
                let pad = self.padding as i32;
                add(plan.load_timed(input, [width, height], x as i32 - pad, y as i32 - pad)?);
                plan.run(&mut |share| progress((done + share) / count))?;
                add(plan.seconds().map(|(all, _)| all));
                let area = Area {
                    x: (x * scale) as i32,
                    y: (y * scale) as i32,
                    width: tiles.core[0] * scale,
                    height: tiles.core[1] * scale,
                };
                add(plan.store_timed([self.padding * scale; 2], output, width * scale, area)?);
                done += 1.0;
                if !progress(done / count) {
                    return Err(Error::Stopped);
                }
            }
        }
        self.image_seconds = seconds;
        Ok(output_bytes as usize)
    }

    /// GPU time of the last successful image in seconds, with all tiles and the
    /// copies to and from them.
    pub fn image_seconds(&self) -> Option<f64> {
        self.image_seconds
    }

    /// GPU time of the last tile in seconds: (all steps, longest step).
    pub fn seconds(&self) -> Option<(f64, f64)> {
        self.plan.as_ref()?.seconds()
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::gpu::tests::{inject, open};
    use crate::graph::Graph;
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
