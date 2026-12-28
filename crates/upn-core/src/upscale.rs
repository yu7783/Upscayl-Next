//! Upscaling of pictures and video frames with whatever runtime the model needs:
//! upn-engine on its GPU thread, else upscayl-bin or Python.

use std::sync::{Arc, Mutex};

use crate::fallback::{self, External, Tools};
use crate::gpu::{self, State, Threads};
use crate::jobs::{lock, JobContext};
use crate::models::{ModelSpec, Runtime};
use crate::output::TempDirs;
use crate::paths::Paths;
use crate::pixels::{self, bleed_transparent_pixels, Pixels, TRANSFORMS};
use crate::types::ImageFormat;
use crate::{Error, Result};

/// The size of the result, as the settings of the page choose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Size {
    /// What the model produces.
    #[default]
    Native,
    /// This many times the input.
    Scale(u32),
    /// This wide; the height follows, rounded down.
    Width(u32),
}

impl Size {
    /// The size of the result for an input, `native` being the scale of the
    /// model.
    pub fn target(self, width: u32, height: u32, native: u32) -> (u32, u32) {
        let times = |side: u32, scale: u32| side.saturating_mul(scale);
        match self {
            Size::Native => (times(width, native), times(height, native)),
            Size::Scale(scale) => (times(width, scale), times(height, scale)),
            Size::Width(new) => {
                let height = u64::from(height) * u64::from(new) / u64::from(width.max(1));
                (new.max(1), u32::try_from(height).unwrap_or(u32::MAX).max(1))
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub size: Size,
    /// Input pixels per tile; 0 picks one.
    pub tile: u32,
    /// Run 8 flipped and rotated copies and average them.
    pub tta: bool,
    /// The GPU id setting: "", "0" or "0,1" (pictures use the first).
    pub gpu: String,
    /// Keep transparency (PNG and WebP results). Without it the alpha of the
    /// result is opaque or meaningless.
    pub keep_alpha: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    /// From 0 to 1.
    Fraction(f32),
    /// The model is done and the result is resized to the requested size.
    Resizing,
    /// An external runtime ran out of GPU memory and starts again with smaller
    /// tiles.
    Retry { tile: u32 },
}

pub struct Upscalers {
    threads: Threads,
    paths: Paths,
    temp: TempDirs,
    tools: Mutex<Option<Tools>>,
}

/// Run the model, 8 times and averaged with TTA. `into` gets `scale` times the
/// size of the input.
#[allow(clippy::too_many_arguments)]
fn run_model(
    state: &mut State,
    model: &ModelSpec,
    input: &[u8],
    (width, height): (u32, u32),
    tile: u32,
    tta: bool,
    report: &mut dyn FnMut(f32) -> bool,
    into: &mut [u8],
    scratch: &mut Scratch,
) -> Result<()> {
    let mut retried = false;
    loop {
        let upscaler = state.upscaler(model)?;
        let done = if tta {
            averaged(
                upscaler,
                input,
                (width, height),
                tile,
                report,
                into,
                scratch,
            )
        } else {
            upscaler.run_into(input, width, height, tile, report, into)
        };
        let result = state.note(done);
        // The engine already tried smaller tiles; the other models may be what
        // takes the memory.
        match result {
            Err(Error::Failed(message))
                if message == fallback::OUT_OF_MEMORY_MESSAGE && !retried =>
            {
                retried = true;
                if !state.keep_only_last() {
                    return Err(Error::Failed(message));
                }
            }
            result => return result,
        }
    }
}

/// Buffers of TTA, kept so that video frames allocate nothing.
#[derive(Default)]
struct Scratch {
    turned: Vec<u8>,
    result: Vec<u8>,
    back: Vec<u8>,
    sum: Vec<u16>,
}

fn averaged(
    upscaler: &mut upn_engine::upscale::Upscaler,
    input: &[u8],
    (width, height): (u32, u32),
    tile: u32,
    report: &mut dyn FnMut(f32) -> bool,
    into: &mut [u8],
    scratch: &mut Scratch,
) -> upn_engine::Result<()> {
    let scale = upscaler.model().graph.scale;
    scratch.turned.resize(input.len(), 0);
    scratch.result.resize(into.len(), 0);
    scratch.back.resize(into.len(), 0);
    scratch.sum.clear();
    scratch.sum.resize(into.len(), 0);
    // Turns with swapped sides come last: the plan is then made only twice.
    for t in 0..TRANSFORMS {
        pixels::turn(input, width, height, t, false, &mut scratch.turned);
        let (w, h) = if t & 4 != 0 {
            (height, width)
        } else {
            (width, height)
        };
        let mut part = |p: f32| report((f32::from(t) + p) / f32::from(TRANSFORMS));
        upscaler.run_into(&scratch.turned, w, h, tile, &mut part, &mut scratch.result)?;
        pixels::turn(
            &scratch.result,
            w * scale,
            h * scale,
            t,
            true,
            &mut scratch.back,
        );
        for (sum, &value) in scratch.sum.iter_mut().zip(&scratch.back) {
            *sum += u16::from(value);
        }
    }
    let count = u16::from(TRANSFORMS);
    for (value, &sum) in into.iter_mut().zip(&scratch.sum) {
        *value = ((sum + count / 2) / count) as u8;
    }
    Ok(())
}

impl Upscalers {
    pub(crate) fn new(paths: Paths, temp: TempDirs) -> Upscalers {
        Upscalers {
            threads: Threads::new(paths.data.clone()),
            paths,
            temp,
            tools: Mutex::default(),
        }
    }

    /// Whether a GPU without saved tuning is measured when first opened. Tests
    /// switch it off.
    pub fn set_tuning(&self, on: bool) {
        self.threads.set_tuning(on);
    }

    /// upscayl-bin and Python. Looked up every time: the Python backend can be
    /// set up while the app is open.
    pub fn tools(&self) -> Tools {
        let chosen = lock(&self.tools).clone();
        chosen.unwrap_or_else(|| Tools::find(&self.paths))
    }

    /// Use these programs instead of the ones that would be found.
    pub fn set_tools(&self, tools: Tools) {
        *lock(&self.tools) = Some(tools);
    }

    /// Upscale one picture. The result has the size `options.size`; its alpha
    /// is the upscaled alpha of the input when `keep_alpha` is set. Blocks; the
    /// caller reads and writes the files.
    pub fn picture(
        &self,
        job: &Arc<JobContext>,
        image: &Pixels,
        model: &ModelSpec,
        options: &Options,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pixels> {
        job.check()?;
        let alpha = options.keep_alpha && image.has_alpha();
        let mut input = image.clone();
        if alpha {
            bleed_transparent_pixels(&mut input.rgba, input.width, input.height);
        }
        if model.runtime == Runtime::Ncnn {
            match self.on_engine(job, Arc::new(input.clone()), model, options, progress) {
                Ok(mut result) => {
                    if alpha {
                        image.copy_alpha_to(&mut result)?;
                    }
                    return self.sized(image, result, options.size, None, progress);
                }
                Err(Error::Unsupported(_)) => {}
                Err(error) => return Err(error),
            }
        }
        // The external programs treat alpha themselves.
        if !alpha {
            input.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        let result = self.on_external(job, &input, model, options, progress)?;
        self.sized(image, result, options.size, Some(model), progress)
    }

    /// Resize to the requested size where the runtime did not already.
    fn sized(
        &self,
        input: &Pixels,
        result: Pixels,
        size: Size,
        external: Option<&ModelSpec>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pixels> {
        let native = match external {
            // Only known from the result of an external program.
            Some(_) if size == Size::Native => return Ok(result),
            Some(_) => 1,
            None => result.width / input.width,
        };
        let (width, height) = size.target(input.width, input.height, native);
        if (width, height) == (result.width, result.height) {
            return Ok(result);
        }
        progress(Progress::Resizing);
        result.resize(width, height)
    }

    fn on_engine(
        &self,
        job: &Arc<JobContext>,
        input: Arc<Pixels>,
        model: &ModelSpec,
        options: &Options,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pixels> {
        // Fails here, without a GPU, for what the engine cannot run.
        let scale = model.graph_scale()?;
        let width = input.width.saturating_mul(scale);
        let height = input.height.saturating_mul(scale);
        let index = gpu::indices(&options.gpu)?[0];
        let (model, tile, tta) = (model.clone(), options.tile, options.tta);
        let work = move |state: &mut State, report: &mut dyn FnMut(f32) -> bool| {
            let mut output = pixels::buffer(width, height, 4)?;
            run_model(
                state,
                &model,
                &input.rgba,
                (input.width, input.height),
                tile,
                tta,
                report,
                &mut output,
                &mut Scratch::default(),
            )?;
            Pixels::new(width, height, output)
        };
        self.threads
            .run(index, job, work, &mut |p| progress(Progress::Fraction(p)))
    }

    fn on_external(
        &self,
        job: &Arc<JobContext>,
        input: &Pixels,
        model: &ModelSpec,
        options: &Options,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pixels> {
        let folder = self.temp.create(&self.paths.temp, "upscayl-engine-")?;
        let source = folder.path().join("input.png");
        let target = folder.path().join("output.png");
        let buffer = image::RgbaImage::from_raw(input.width, input.height, input.rgba.clone())
            .ok_or_else(|| Error::failed("Not a picture."))?;
        buffer
            .save(&source)
            .map_err(|e| Error::Failed(format!("Could not write {}: {e}", source.display())))?;
        let request = External {
            input: source,
            output: target.clone(),
            model: model.clone(),
            format: ImageFormat::Png,
            size: options.size,
            compression: 0,
            tile: options.tile,
            tta: options.tta,
            gpu: options.gpu.clone(),
            threads: None,
        };
        fallback::run(&self.tools(), job, &request, &mut |event| match event {
            fallback::Event::Percent(p) => progress(Progress::Fraction(p / 100.0)),
            fallback::Event::Retry { tile } => progress(Progress::Retry { tile }),
            fallback::Event::Resizing => progress(Progress::Resizing),
            fallback::Event::Successful | fallback::Event::Text(_) => {}
        })?;
        let unread = |e: &dyn std::fmt::Display| {
            Error::Failed(format!("Could not read the upscaled picture: {e}"))
        };
        let mut reader = image::ImageReader::open(&target).map_err(|e| unread(&e))?;
        // Our own file; the default limit of 512 MB is less than large results.
        reader.no_limits();
        let result = reader.decode().map_err(|e| unread(&e))?.into_rgba8();
        Pixels::new(result.width(), result.height(), result.into_raw())
    }

    /// Prepare to upscale the frames of a video, all `width` x `height`. Fails
    /// with `Unsupported` when the model does not run in upn-engine; use
    /// `fallback::run_folder` on frame files then.
    pub fn frames<'a>(
        &'a self,
        job: &Arc<JobContext>,
        model: &ModelSpec,
        options: &Options,
        width: u32,
        height: u32,
    ) -> Result<Frames<'a>> {
        if model.runtime != Runtime::Ncnn {
            return Err(Error::Unsupported("a Python model".into()));
        }
        let scale = model.graph_scale()?;
        let index = gpu::indices(&options.gpu)?[0];
        let bytes = |w: u32, h: u32| u64::from(w) * u64::from(h) * 4;
        let input = pixels::buffer(width, height, 4)?;
        let output = pixels::buffer(width.saturating_mul(scale), height.saturating_mul(scale), 4)?;
        if bytes(width, height) == 0 {
            return Err(Error::failed("The video has no picture."));
        }
        // Load now, so that a broken model or GPU is known before decoding.
        let loaded = model.clone();
        self.threads.run(
            index,
            job,
            move |state, _: &mut dyn FnMut(f32) -> bool| state.upscaler(&loaded).map(|_| ()),
            &mut |_| {},
        )?;
        Ok(Frames {
            threads: &self.threads,
            job: job.clone(),
            model: model.clone(),
            index,
            size: (width, height),
            scale,
            tile: options.tile,
            tta: options.tta,
            buffers: Some((input, output, Scratch::default())),
        })
    }
}

/// The frames of one video. Each frame is one piece of work on the GPU thread.
pub struct Frames<'a> {
    threads: &'a Threads,
    job: Arc<JobContext>,
    model: ModelSpec,
    index: usize,
    size: (u32, u32),
    scale: u32,
    tile: u32,
    tta: bool,
    /// Go to the GPU thread and back; none after an error.
    buffers: Option<(Vec<u8>, Vec<u8>, Scratch)>,
}

impl Frames<'_> {
    /// Output size divided by input size, from the graph of the model.
    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub fn output_size(&self) -> (u32, u32) {
        (self.size.0 * self.scale, self.size.1 * self.scale)
    }

    /// Upscale one opaque RGBA frame into `output`, which has the size of
    /// `output_size`.
    pub fn process(&mut self, input: &[u8], output: &mut [u8]) -> Result<()> {
        let lost = || Error::failed("The upscaler stopped after an earlier error.");
        let (mut source, mut target, mut scratch) = self.buffers.take().ok_or_else(lost)?;
        if input.len() != source.len() || output.len() != target.len() {
            self.buffers = Some((source, target, scratch));
            return Err(Error::failed("The video frame has the wrong size."));
        }
        source.copy_from_slice(input);
        let (model, size, tile, tta) = (self.model.clone(), self.size, self.tile, self.tta);
        let work = move |state: &mut State, report: &mut dyn FnMut(f32) -> bool| {
            run_model(
                state,
                &model,
                &source,
                size,
                tile,
                tta,
                report,
                &mut target,
                &mut scratch,
            )?;
            Ok((source, target, scratch))
        };
        let buffers = self
            .threads
            .run(self.index, &self.job, work, &mut |_: f32| {})?;
        output.copy_from_slice(&buffers.1);
        self.buffers = Some(buffers);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Set up AI backend" can be run while the app is open.
    #[test]
    fn a_backend_that_is_set_up_later_is_found() {
        let folder = crate::testing::TempFolder::new("late-python");
        let mut paths = crate::testing::paths(folder.path());
        paths.resources = folder.path().join("resources");
        let venv = paths.resources.join("native/.venv");
        std::fs::create_dir_all(paths.resources.join("native")).unwrap();
        let host = Arc::new(crate::testing::RecordingHost::default());
        let app = crate::App::new(host, paths);
        let python = venv.join(if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python"
        });
        assert_ne!(app.upscalers.tools().python.as_ref(), Some(&python));
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        assert_eq!(app.upscalers.tools().python, Some(python));
    }

    #[test]
    fn sizes_as_version_2_computes_them() {
        assert_eq!(Size::Width(200).target(101, 67, 4), (200, 132));
        assert_eq!(Size::Width(203).target(101, 67, 4), (203, 134));
        assert_eq!(Size::Width(250).target(101, 67, 4), (250, 165));
        assert_eq!(Size::Scale(8).target(10, 20, 4), (80, 160));
        assert_eq!(Size::Native.target(10, 20, 2), (20, 40));
        assert_eq!(Size::Width(1).target(1000, 2, 4), (1, 1));
    }
}
