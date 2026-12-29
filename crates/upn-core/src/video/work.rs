//! From the source frames to the encoded segments, in two ways: through memory
//! with upn-engine, or through picture files for RIFE and for the models that
//! only the external programs can run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

use crate::family::Members;
use upn_media::pipeline::{self, Config};
use upn_media::Error as MediaError;

use crate::jobs::{lock, JobContext};
use crate::types::{VideoSegment, VideoSessionManifest};
use crate::{channels, App, Error, Result};

use super::args::{self, Args, Encode, Profile, StreamInput};
use super::direct::{Differential, Director, Setup};
use super::files::{self, FilesModel};
use super::mixer::Mixed;
use super::pipe::{self, Decoded, FrameSource, Kills, SegmentSink, SourceRequest};
use super::session;

/// What has to be done, fixed before the first frame.
pub struct Plan {
    pub ffmpeg: PathBuf,
    pub decode_hardware: Option<Args>,
    pub decode_software: Args,
    /// Size of the source frames.
    pub size: (u32, u32),
    /// Size asked for.
    pub target: (u32, u32),
    pub fps_rational: String,
    pub fps: f64,
    pub sar: Option<(u32, u32)>,
    pub profile: Profile,
    pub encoder: String,
    pub factor: u32,
    pub rife: Option<PathBuf>,
    pub dedup: bool,
    pub differential: Differential,
    /// Set for the automatic mixture when there are members to mix.
    pub members: Option<Arc<Members>>,
    /// The weight of the anime model in drawn scenes; 0 when it takes no part.
    pub anime: u16,
    /// Scenes that are not drawn are restored.
    pub restore: bool,
    /// Source frames per segment; `u64::MAX` for one encoder for everything.
    pub per: u64,
    /// Where segments go.
    pub segments: PathBuf,
    /// Set when one encoder writes the whole result.
    pub single: Option<(PathBuf, Option<StreamInput>)>,
    pub gpu: String,
}

impl Plan {
    pub fn segment(&self, index: u64) -> PathBuf {
        let name = format!("seg_{index:05}.{}", self.profile.container);
        self.segments.join(name)
    }

    fn part(&self, index: u64) -> PathBuf {
        let name = format!("seg_{index:05}.part.{}", self.profile.container);
        self.segments.join(name)
    }

    /// The arguments of the encoder of a segment whose frames have this size.
    pub fn encoder_args(&self, index: u64, input: (u32, u32)) -> Args {
        let rife = self.rife.is_some() && self.factor > 1;
        let fps = if rife {
            args::scale_fps(&self.fps_rational, self.factor)
        } else {
            self.fps_rational.clone()
        };
        let (output, streams, whole) = match &self.single {
            Some((output, streams)) => (output.clone(), streams.as_ref(), true),
            None => (self.part(index), None, false),
        };
        let request = Encode {
            input,
            target: self.target,
            fps: &fps,
            sar: self.sar,
            interpolate: if rife { 1 } else { self.factor },
            profile: self.profile,
            encoder: &self.encoder,
            streams,
            whole,
        };
        args::encode(&request, &output)
    }
}

/// The number of the `n`th segment (from 0) that is still to do.
pub fn pending(done: &BTreeSet<u64>, n: u64) -> u64 {
    let mut index = 0;
    for _ in 0..=n {
        index += 1;
        while done.contains(&index) {
            index += 1;
        }
    }
    index
}

/// What is finished, in memory and in the manifest.
pub struct Ledger<'a> {
    pub app: &'a App,
    pub manifest: Mutex<VideoSessionManifest>,
    /// The session folder of a resumable job.
    pub folder: Option<PathBuf>,
    /// Tell the page about finished segments.
    pub events: bool,
    /// Skipped duplicates of segments that are not accepted yet.
    pub skipped: Mutex<BTreeMap<u64, u64>>,
}

impl Ledger<'_> {
    pub fn skip(&self, segment: u64) {
        *lock(&self.skipped).entry(segment).or_default() += 1;
    }

    /// A segment file is complete: give it its name and remember it.
    pub fn accept(&self, plan: &Plan, index: u64, frames: u64) -> std::io::Result<()> {
        let file = plan.segment(index);
        if plan.single.is_none() {
            crate::output::rename(&plan.part(index), &file)?;
        }
        let mut manifest = lock(&self.manifest);
        manifest.completed_chunks.push(index);
        manifest.completed_chunks.sort_unstable();
        manifest.segment_frames.insert(index, frames);
        manifest.skipped_duplicate_frames += lock(&self.skipped).remove(&index).unwrap_or(0);
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        session::save(folder, &mut manifest)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        if self.events {
            let before = (index - 1).saturating_mul(plan.per);
            let playable = matches!(
                (plan.profile.codec, plan.profile.container),
                ("h264", "mp4") | ("vp9", "webm")
            );
            self.app.allow_file(&file);
            self.app.emit(
                channels::VIDEO_SEGMENT,
                VideoSegment {
                    session_id: manifest.session_id.clone(),
                    index,
                    path: file.to_string_lossy().into_owned(),
                    start_seconds: before as f64 / plan.fps,
                    duration_seconds: frames as f64 / plan.fps,
                    playable,
                },
            );
        }
        Ok(())
    }
}

/// Source frames read, and frames finished in this run.
pub type Watch<'a> = dyn FnMut(u64, u64) + 'a;

/// Errors of the pipeline in the words of version 2.
pub fn media_error(error: MediaError, single: bool) -> Error {
    use upn_media::error::Role;
    match error {
        MediaError::Stopped => Error::Stopped,
        MediaError::Ffmpeg { role, status, log } => {
            let what = match (role, single) {
                (Role::Decoder, _) => "FFmpeg failed while extracting video frames",
                (Role::Encoder, false) => "FFmpeg segment encode failed",
                (Role::Encoder, true) => "FFmpeg failed while encoding the upscaled video",
            };
            Error::Failed(exit_text(what, status.code(), &log))
        }
        MediaError::Start { error, .. } => {
            Error::Failed(format!("Failed to launch FFmpeg: {error}"))
        }
        other => Error::Failed(other.to_string()),
    }
}

/// "what (exit N). the last lines".
pub fn exit_text(what: &str, code: Option<i32>, log: &str) -> String {
    let lines: Vec<&str> = log
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" | ");
    let code = code.map_or_else(|| "?".to_string(), |code| code.to_string());
    format!("{what} (exit {code}). {tail}")
        .trim_end()
        .to_string()
}

pub struct Work<'a, 'b> {
    pub job: &'a Arc<JobContext>,
    pub plan: &'a Plan,
    pub ledger: &'a Ledger<'b>,
    pub done: BTreeSet<u64>,
    pub seen: Arc<Decoded>,
    pub kills: Kills,
}

impl Work<'_, '_> {
    /// `reach` of the model, none when it cannot compute parts.
    pub fn source(&self, reach: Option<u32>) -> Result<FrameSource> {
        let setup = Setup {
            size: self.plan.size,
            per: self.plan.per,
            done: self.done.clone(),
            differential: match reach {
                Some(_) => self.plan.differential,
                None => Differential::Off,
            },
            reach: reach.unwrap_or(0),
            members: self.plan.members.clone(),
            anime: self.plan.anime,
            restore: self.plan.restore,
        };
        let request = SourceRequest {
            ffmpeg: self.plan.ffmpeg.clone(),
            hardware: self.plan.decode_hardware.clone(),
            software: self.plan.decode_software.clone(),
            director: Director::new(setup, self.seen.tally.clone()),
        };
        FrameSource::new(request, self.seen.clone(), &self.kills)
            .map_err(|error| media_error(error, false))
    }

    /// Decoder, engine and encoder at once.
    pub fn through_memory(&self, mut frames: Mixed, watch: &mut Watch) -> Result<()> {
        let plan = self.plan;
        let single = plan.single.is_some();
        let (width, height) = plan.size;
        let input_bytes = width as usize * height as usize * 4;
        let output = frames.output_size();
        let output_bytes = output.0 as usize * output.1 as usize * 4;
        let source = self.source(frames.reach())?;
        let orders = source.orders();
        let failure: pipe::Failure = Arc::default();
        let (closing, to_close) = sync_channel(0);
        let (alive, closed) = sync_channel::<()>(0);
        let written = Mutex::new(0);
        // The last source frame and its result, for repeated frames.
        let (mut last_input, mut last_output) = (Vec::new(), Vec::new());
        let mut last_drawn = false;
        let mut engine_error = None;
        let result = std::thread::scope(|scope| {
            let (failure_of, ledger, job) = (&failure, self.ledger, self.job);
            scope.spawn(move || {
                let _alive = alive;
                pipe::close_segments(to_close, job, failure_of, &mut |index, count| {
                    ledger.accept(plan, index, count)
                });
            });
            let sink = SegmentSink::new(
                plan.ffmpeg.clone(),
                move |index| plan.encoder_args(index, output),
                plan.per,
                self.done.clone(),
                closing,
                closed,
                failure.clone(),
                self.kills.clone(),
            );
            pipeline::run(
                source,
                sink,
                Config::new(input_bytes, output_bytes),
                |index, input, result: &mut [u8]| {
                    let new_segment = index % plan.per == 0;
                    let order = lock(&orders).pop_front().unwrap_or_default();
                    if let Some(members) = &plan.members {
                        frames.set_mixture(members, order.mix);
                    }
                    // Nothing to compute by the differential processing either.
                    let idle = order.changed.as_ref().is_none_or(Vec::is_empty);
                    let again = idle && !new_segment && order.drawn == last_drawn;
                    if plan.dedup && again && input == &last_input[..] {
                        result.copy_from_slice(&last_output);
                        ledger.skip(pending(&self.done, index / plan.per));
                        return Ok(());
                    }
                    let done = frames.process(input, order.changed.as_deref(), order.drawn, result);
                    if let Err(error) = done {
                        engine_error = Some(error);
                        return Err(MediaError::Stopped);
                    }
                    if plan.dedup {
                        last_input.clear();
                        last_input.extend_from_slice(input);
                        last_output.clear();
                        last_output.extend_from_slice(result);
                        last_drawn = order.drawn;
                    }
                    Ok(())
                },
                |count| {
                    *lock(&written) = count;
                    watch(self.seen.frames.load(Ordering::SeqCst), count);
                    !job.stopped()
                },
            )
        });
        self.job.check()?;
        if let Some(error) = engine_error {
            return Err(error);
        }
        // A failure of an encoder that was closing also breaks the pipeline.
        if let Some(error) = lock(&failure).take() {
            return Err(media_error(error, single));
        }
        let stats = result.map_err(|error| media_error(error, single))?;
        // Where the time went: a slow run can be explained from the log.
        let each = |time: std::time::Duration| time.as_secs_f64() / stats.frames.max(1) as f64;
        self.ledger.app.log(&format!(
            "Video: {} frames in {:.1} s; per frame {:.3} s upscaling, {:.3} s waiting for the \
             decoder, {:.3} s for the encoder",
            stats.frames,
            stats.total.as_secs_f64(),
            each(stats.process),
            each(stats.wait_for_source),
            each(stats.wait_for_sink),
        ));
        Ok(())
    }

    /// Segment by segment with picture files, without overlap.
    pub fn through_files(&self, model: FilesModel, watch: &mut Watch) -> Result<()> {
        files::run(self, model, watch)
    }
}

/// Remove unfinished segment files.
pub fn remove_parts(segments: &Path) {
    let Ok(entries) = std::fs::read_dir(segments) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().contains(".part.") {
            remove_file(&entry.path());
        }
    }
}

/// A killed process can hold its file a little longer.
pub fn remove_file(path: &Path) {
    for _ in 0..10 {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => return,
        }
    }
}
