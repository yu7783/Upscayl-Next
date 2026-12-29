//! Segments through picture files: RIFE works on folders, and upscayl-bin and
//! Python take no frames from memory.

use std::path::{Path, PathBuf};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use upn_media::frames::Encoder;

use crate::fallback::{self, External, Tools};
use crate::jobs::lock;
use crate::models::ModelSpec;
use crate::process;
use crate::types::ImageFormat;
use crate::upscale::Size;
use crate::{Error, Result};

use super::mixer::Mixed;
use super::pipe;
use super::work::{exit_text, media_error, pending, Watch, Work};

/// Who upscales the pictures.
pub enum FilesModel<'a, 'f> {
    Engine(Box<Mixed<'f>>),
    External {
        tools: Tools,
        model: ModelSpec,
        tile: u32,
        tta: bool,
        threads: Option<String>,
        /// Told about a retry: segment and tile size.
        retry: &'a mut dyn FnMut(u64, u32),
    },
}

fn broken(what: &str, path: &Path, error: &dyn std::fmt::Display) -> Error {
    Error::Failed(format!("Could not {what} {}: {error}", path.display()))
}

fn write_png(path: &Path, rgba: &[u8], (width, height): (u32, u32)) -> Result<()> {
    let file = std::fs::File::create(path).map_err(|e| broken("write", path, &e))?;
    let encoder = PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        CompressionType::Fast,
        FilterType::Sub,
    );
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| broken("write", path, &e))
}

/// Pixels of an upscaled picture.
fn read_png(path: &Path) -> Result<(Vec<u8>, (u32, u32))> {
    let mut reader = image::ImageReader::open(path).map_err(|e| broken("read", path, &e))?;
    // Our own file; the default limit is less than large results.
    reader.no_limits();
    let picture = reader.decode().map_err(|e| broken("read", path, &e))?;
    let mut picture = picture.into_rgba8();
    let size = picture.dimensions();
    picture.pixels_mut().for_each(|p| p[3] = 255);
    Ok((picture.into_raw(), size))
}

fn name(number: usize) -> String {
    format!("frame_{number:08}.png")
}

fn empty_folder(folder: &Path) -> Result<()> {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder)?;
    Ok(())
}

pub fn run(work: &Work, mut model: FilesModel, watch: &mut Watch) -> Result<()> {
    let plan = work.plan;
    // Whole frames here: the pictures are written one by one anyway.
    let mut source = work.source(None)?;
    let orders = source.orders();
    let (width, height) = plan.size;
    let mut frame = vec![0; width as usize * height as usize * 4];
    let mut previous = Vec::new();
    let root = plan.segments.with_file_name("frames");
    let (inputs, outputs) = (root.join("in"), root.join("out"));
    let (mat, rife_out) = (root.join("mat"), root.join("rife"));
    let mut finished = 0;
    for ordinal in 0.. {
        let index = pending(&work.done, ordinal);
        for folder in [&inputs, &outputs] {
            empty_folder(folder)?;
        }
        // The unique pictures and, for every source frame, which one it is.
        let mut order: Vec<usize> = Vec::new();
        let mut unique = 0;
        previous.clear();
        while (order.len() as u64) < plan.per {
            work.job.check()?;
            let more = source.next_frame(&mut frame);
            work.job.check()?;
            if !more.map_err(|e| media_error(e, false))? {
                break;
            }
            let next = lock(&orders).pop_front().unwrap_or_default();
            if let (FilesModel::Engine(frames), Some(members)) = (&mut model, &plan.members) {
                frames.set_mixture(members, next.mix);
            }
            if plan.dedup && !order.is_empty() && frame == previous {
                order.push(unique);
                work.ledger.skip(index);
                continue;
            }
            unique += 1;
            order.push(unique);
            match &mut model {
                FilesModel::Engine(frames) => {
                    let size = frames.output_size();
                    let mut result = vec![0; size.0 as usize * size.1 as usize * 4];
                    frames.process(&frame, None, next.drawn, &mut result)?;
                    write_png(&outputs.join(name(unique)), &result, size)?;
                    finished += 1;
                }
                FilesModel::External { .. } => {
                    write_png(&inputs.join(name(unique)), &frame, plan.size)?;
                }
            }
            if plan.dedup {
                previous.clone_from(&frame);
            }
            watch(
                work.seen.frames.load(std::sync::atomic::Ordering::SeqCst),
                finished,
            );
        }
        let count = order.len() as u64;
        if count == 0 {
            break;
        }
        if let FilesModel::External {
            tools,
            model,
            tile,
            tta,
            threads,
            retry,
        } = &mut model
        {
            let request = External {
                input: inputs.clone(),
                output: outputs.clone(),
                model: model.clone(),
                format: ImageFormat::Png,
                size: Size::Native,
                compression: 0,
                tile: *tile,
                tta: *tta,
                gpu: plan.gpu.clone(),
                threads: threads.clone(),
            };
            // A smaller tile that worked is kept for the later segments.
            *tile = fallback::run(tools, work.job, &request, &mut |event| {
                if let fallback::Event::Retry { tile } = event {
                    retry(index, tile);
                }
            })?;
            finished += count;
        }
        if let Some(missing) = (1..=unique).find(|&n| !outputs.join(name(n)).is_file()) {
            return Err(Error::Failed(format!(
                "Expected upscaled frame was not produced: {}",
                name(missing)
            )));
        }
        work.job.check()?;

        let factor = plan.factor as usize;
        let pictures: Vec<PathBuf> = match &plan.rife {
            Some(rife) if factor > 1 && order.len() > 1 => {
                interpolate(work, rife, &outputs, &order, &mat, &rife_out)?
            }
            // A single frame has nothing to interpolate to.
            Some(_) if factor > 1 => vec![outputs.join(name(order[0])); factor],
            _ => order.iter().map(|&n| outputs.join(name(n))).collect(),
        };
        encode(work, index, count, &pictures)?;
        watch(
            work.seen.frames.load(std::sync::atomic::Ordering::SeqCst),
            finished,
        );
        if count < plan.per {
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// RIFE over the frames of one segment, repeated frames included.
fn interpolate(
    work: &Work,
    rife: &Path,
    outputs: &Path,
    order: &[usize],
    mat: &Path,
    result: &Path,
) -> Result<Vec<PathBuf>> {
    empty_folder(mat)?;
    empty_folder(result)?;
    for (at, &number) in order.iter().enumerate() {
        let (from, to) = (outputs.join(name(number)), mat.join(name(at + 1)));
        if std::fs::hard_link(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
        }
    }
    let frames = order.len() as u64 * u64::from(work.plan.factor);
    let mut command = process::command(rife);
    command.args(super::args::rife(mat, result, frames, &work.plan.gpu).0);
    let run =
        process::stream(command, Some(work.job), &mut |_| true).map_err(|error| match error {
            Error::Stopped => Error::Stopped,
            other => Error::Failed(format!("RIFE interpolation failed to start: {other}")),
        })?;
    if !run.status.success() {
        return Err(Error::Failed(exit_text(
            "RIFE interpolation failed",
            run.status.code(),
            &run.tail,
        )));
    }
    let mut made: Vec<PathBuf> = std::fs::read_dir(result)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "png"))
        .collect();
    made.sort();
    if made.is_empty() {
        return Err(Error::Failed(format!(
            "RIFE interpolation created no frames. {}",
            run.tail.trim()
        )));
    }
    Ok(made)
}

/// One segment from pictures; a picture that repeats is read once.
fn encode(work: &Work, index: u64, count: u64, pictures: &[PathBuf]) -> Result<()> {
    let plan = work.plan;
    let fail = |e| media_error(e, false);
    let mut open: Option<(Encoder, (u32, u32))> = None;
    let mut held: Option<(&Path, Vec<u8>)> = None;
    for picture in pictures {
        work.job.check()?;
        if held.as_ref().is_none_or(|(path, _)| *path != picture) {
            let (pixels, size) = read_png(picture)?;
            if open.is_none() {
                let args = plan.encoder_args(index, size);
                open = Some((
                    pipe::encoder(&plan.ffmpeg, &args, &work.kills).map_err(fail)?,
                    size,
                ));
            }
            held = Some((picture, pixels));
        }
        if let (Some((encoder, _)), Some((_, pixels))) = (&mut open, &held) {
            encoder.write_frame(pixels).map_err(fail)?;
        }
    }
    if let Some((encoder, _)) = open {
        encoder.close().map_err(fail)?;
        work.job.check()?;
        work.ledger.accept(plan, index, count)?;
    }
    Ok(())
}
