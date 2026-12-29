//! The frames of a video through more than one run of the engine: the model of
//! the job, in drawn scenes mixed with the anime model, and for the highest
//! effort each also on the mirrored frame. Every run has its own `Frames`, so
//! that each one still computes only what changed in its own picture. Scenes
//! that are not drawn are restored at the end, always from the whole frame, so
//! the results in the `Frames` stay as the engine made them.

use std::sync::Arc;

use upn_engine::upscale::Rect;

use crate::effort::{VideoPlan, ANIME_VIDEO_ID, WHOLE};
use crate::family::{Members, Mix};
use crate::jobs::JobContext;
use crate::mix::Restore;
use crate::models::{self, ModelSpec};
use crate::upscale::{Frames, Options};
use crate::{App, Error, Result};

/// One model, on the frame and if asked on its mirror image too.
struct Turns<'a> {
    straight: Frames<'a>,
    mirrored: Option<Frames<'a>>,
}

/// The mirror image of the frame at hand and of its changed parts.
#[derive(Default)]
struct Mirror {
    frame: Vec<u8>,
    parts: Vec<Rect>,
}

/// The results of one model for a frame: as it is, and of the mirrored frame.
type Results<'r> = (&'r [u8], Option<&'r [u8]>);

impl<'a> Turns<'a> {
    fn run(
        &mut self,
        input: &[u8],
        changed: Option<&[Rect]>,
        mirror: &Mirror,
    ) -> Result<Results<'_>> {
        let straight = self.straight.run(input, changed)?;
        let mirrored = match &mut self.mirrored {
            Some(frames) => {
                let parts = changed.map(|_| &mirror.parts[..]);
                Some(frames.run(&mirror.frame, parts)?)
            }
            None => None,
        };
        Ok((straight, mirrored))
    }

    /// The last results are not those of the frame before the next one.
    fn invalidate(&mut self) {
        self.straight.invalidate();
        if let Some(frames) = &mut self.mirrored {
            frames.invalidate();
        }
    }
}

pub struct Mixed<'a> {
    core: Turns<'a>,
    /// The anime model, its weight of `WHOLE` in drawn scenes and its files.
    anime: Option<(Turns<'a>, u16, ModelSpec)>,
    /// For the scenes that are not drawn.
    restore: Option<Restore>,
    job: Arc<JobContext>,
    width: u32,
    height: u32,
    mirror: Mirror,
}

impl<'a> Mixed<'a> {
    /// Load what `plan` needs for frames of this size. Fails like
    /// `Upscalers::frames` for the model of the job; without the anime model
    /// the job goes on and `warn` is told why.
    pub fn load(
        app: &'a App,
        job: &Arc<JobContext>,
        model: &ModelSpec,
        options: &Options,
        (width, height): (u32, u32),
        plan: VideoPlan,
        warn: &mut dyn FnMut(&str),
    ) -> Result<Mixed<'a>> {
        let turns = |model: &ModelSpec| -> Result<Turns<'a>> {
            let load = || app.upscalers.frames(job, model, options, width, height);
            Ok(Turns {
                straight: load()?,
                mirrored: plan.mirror.then(load).transpose()?,
            })
        };
        let core = turns(model)?;
        let mut anime = None;
        if plan.anime > 0 {
            // Bundled, so never from the folder of custom models.
            let loaded = models::locate(ANIME_VIDEO_ID, None, &app.paths)
                .and_then(|spec| Ok((turns(&spec)?, spec)));
            let without = "Drawn scenes are upscaled without it.";
            match loaded {
                Ok((second, spec)) if second.straight.scale() == core.straight.scale() => {
                    anime = Some((second, plan.anime.min(WHOLE), spec));
                }
                Ok(_) => warn(&format!(
                    "{ANIME_VIDEO_ID} has another scale than {}. {without}",
                    model.id
                )),
                Err(Error::Stopped) => return Err(Error::Stopped),
                Err(error) => warn(&format!(
                    "{ANIME_VIDEO_ID} cannot be used: {error} {without}"
                )),
            }
        }
        Ok(Mixed {
            core,
            anime,
            restore: plan.restore.then(Restore::frames),
            job: job.clone(),
            width,
            height,
            mirror: Mirror::default(),
        })
    }

    pub fn output_size(&self) -> (u32, u32) {
        self.core.straight.output_size()
    }

    /// The weight that drawn scenes really get, of `WHOLE`.
    pub fn anime_weight(&self) -> u16 {
        self.anime.as_ref().map_or(0, |(_, weight, _)| *weight)
    }

    /// The second model, when it takes part.
    pub fn anime_model(&self) -> Option<&ModelSpec> {
        self.anime.as_ref().map(|(_, _, spec)| spec)
    }

    /// The farther reach of the models, see `Frames::reach`; none when one of
    /// them cannot compute parts.
    pub fn reach(&self) -> Option<u32> {
        let core = self.core.straight.reach()?;
        match &self.anime {
            Some((anime, ..)) => Some(core.max(anime.straight.reach()?)),
            None => Some(core),
        }
    }

    /// The mixture of a model family for the model of the job.
    pub fn set_mixture(&mut self, members: &Arc<Members>, mix: Mix) {
        self.core.straight.set_mixture(members, mix);
        if let Some(frames) = &mut self.core.mirrored {
            frames.set_mixture(members, mix);
        }
    }

    /// Upscale one frame into `output`. `changed` is as for
    /// `Frames::process_parts`, none for all of the frame.
    pub fn process(
        &mut self,
        input: &[u8],
        changed: Option<&[Rect]>,
        drawn: bool,
        output: &mut [u8],
    ) -> Result<()> {
        self.upscale(input, changed, drawn, output)?;
        let size = self.output_size();
        match &mut self.restore {
            Some(restore) if !drawn => {
                let from = (self.width, self.height);
                restore.apply(&self.job, output, size, input, from)
            }
            _ => Ok(()),
        }
    }

    /// The results of the models, mixed.
    fn upscale(
        &mut self,
        input: &[u8],
        changed: Option<&[Rect]>,
        drawn: bool,
        output: &mut [u8],
    ) -> Result<()> {
        if self.core.mirrored.is_some() {
            mirror_frame(input, self.width, &mut self.mirror.frame);
            self.mirror.parts.clear();
            let parts = changed.unwrap_or_default();
            mirror_parts(parts, self.width, &mut self.mirror.parts);
        }
        let anime = match &mut self.anime {
            Some((turns, weight, _)) if drawn => {
                Some((turns.run(input, changed, &self.mirror)?, *weight))
            }
            Some((turns, ..)) => {
                turns.invalidate();
                None
            }
            None => None,
        };
        // Nothing to mix: the result of the engine is the result.
        if anime.is_none() && self.core.mirrored.is_none() {
            return match changed {
                Some(parts) => self.core.straight.process_parts(input, parts, output),
                None => self.core.straight.process(input, output),
            };
        }
        let width = self.core.straight.output_size().0;
        let core = self.core.run(input, changed, &self.mirror)?;
        if output.len() != core.0.len() {
            return Err(Error::failed("The video frame has the wrong size."));
        }
        blend(core, anime, width, output);
        Ok(())
    }
}

/// `from` (RGBA rows of `width` pixels) mirrored left to right.
fn mirror_frame(from: &[u8], width: u32, into: &mut Vec<u8>) {
    into.clear();
    into.reserve(from.len());
    for row in from.chunks_exact(width as usize * 4) {
        into.extend(row.chunks_exact(4).rev().flatten());
    }
}

/// Where the parts of a frame are in its mirror image.
fn mirror_parts(parts: &[Rect], width: u32, into: &mut Vec<Rect>) {
    into.extend(parts.iter().map(|part| Rect {
        x: width - part.x - part.width,
        ..*part
    }));
}

/// The weighted mean of the models, each the mean of its turns, rounded once.
/// The models have the same turns.
fn blend(core: Results, anime: Option<(Results, u16)>, width: u32, into: &mut [u8]) {
    let row = width as usize * 4;
    let weight = anime.map_or(0, |(_, weight)| u32::from(weight));
    let turns = 1 + u32::from(core.1.is_some());
    let whole = u32::from(WHOLE) * turns;
    let mut sums = vec![0u32; row];
    for (y, out) in into.chunks_exact_mut(row).enumerate() {
        sums.fill(whole / 2);
        let mut add = |(straight, mirrored): Results, weight: u32| {
            let line = y * row..(y + 1) * row;
            for (sum, &value) in sums.iter_mut().zip(&straight[line.clone()]) {
                *sum += u32::from(value) * weight;
            }
            if let Some(mirrored) = mirrored {
                let pixels = mirrored[line].chunks_exact(4).rev().flatten();
                for (sum, &value) in sums.iter_mut().zip(pixels) {
                    *sum += u32::from(value) * weight;
                }
            }
        };
        add(core, u32::from(WHOLE) - weight);
        if let Some((results, weight)) = anime {
            add(results, u32::from(weight));
        }
        for (out, &sum) in out.iter_mut().zip(&sums) {
            *out = (sum / whole) as u8;
        }
    }
}

#[cfg(test)]
mod tests;
