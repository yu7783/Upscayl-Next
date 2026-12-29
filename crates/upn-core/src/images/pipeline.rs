//! Many pictures: reading, the model and writing overlap, so that the GPU does
//! not wait for the disk. Only a few pictures are in memory at a time.
//!
//! Models that upn-engine cannot run go to upscayl-bin or Python, which work on
//! folders: a group of pictures is put into a folder, upscaled in one start of
//! the program and written like the others.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};

use super::meta::Metadata;
use super::read::{read, Picture};
use super::render::pass_size;
use super::write::{save, Save, Saved};
use super::Run;
use crate::effort::Effort;
use crate::fallback::{self, External, Tools};
use crate::family::AUTO_ID;
use crate::jobs::{lock, JobContext};
use crate::models::{ModelSpec, Runtime};
use crate::output::{Resolved, TempDirs};
use crate::pixels::bleed_transparent_pixels;
use crate::types::ImageFormat;
use crate::upscale::{Options, Progress, Size};
use crate::{mix, App, Error, Pixels, Result};

/// Pictures per start of an external program.
const GROUP: usize = 100;

pub(crate) struct Item {
    pub input: PathBuf,
    /// Its folder exists.
    pub output: PathBuf,
    /// Noted in the output index after writing.
    pub record: Option<Resolved>,
}

/// What upscales the pictures.
pub(crate) enum Models {
    /// One model for all of them.
    One(ModelSpec),
    /// "Auto" above medium: each picture is judged on its own and mixed.
    Mixture {
        effort: Effort,
        custom: Option<PathBuf>,
    },
}

/// The settings for all pictures.
pub(crate) struct Work {
    pub models: Models,
    pub size: Size,
    pub passes: u32,
    pub tile: u32,
    pub tta: bool,
    pub gpu: String,
    pub format: ImageFormat,
    pub compression: u32,
    pub copy_metadata: bool,
    pub face: Option<u32>,
    pub face_required: bool,
    /// "load:proc:save".
    pub threads: Option<String>,
    /// Where the folders for external programs are made.
    pub temp: PathBuf,
}

/// What the caller hears while the pictures are upscaled.
pub(crate) enum Tick {
    /// The model works on a picture: `fraction` of pass `pass` is done.
    Running {
        index: usize,
        pass: u32,
        fraction: f64,
    },
    /// A picture is written, or could not be read.
    Finished { index: usize, written: bool },
}

enum Event {
    Tick(Tick),
    Unreadable(usize, String),
    Saved(Saved),
    Warning(String),
    Fatal(Error),
}

struct Decoded {
    index: usize,
    picture: Picture,
}

struct Upscaled {
    index: usize,
    pixels: Pixels,
    meta: Metadata,
}

struct Shared<'a> {
    app: &'a App,
    job: &'a Arc<JobContext>,
    work: &'a Work,
    items: &'a [Item],
    abort: AtomicBool,
}

impl Shared<'_> {
    fn over(&self) -> bool {
        self.abort.load(Ordering::SeqCst) || self.job.stopped()
    }

    fn fail(&self, events: &Sender<Event>, error: Error) {
        self.abort.store(true, Ordering::SeqCst);
        let _ = events.send(Event::Fatal(error));
    }

    fn running(&self, events: &Sender<Event>, index: usize, pass: u32, fraction: f64) {
        let _ = events.send(Event::Tick(Tick::Running {
            index,
            pass,
            fraction,
        }));
    }
}

fn next<T>(queue: &Mutex<Receiver<T>>) -> Option<T> {
    lock(queue).recv().ok()
}

fn engine(
    shared: &Shared,
    gpu: &str,
    input: &Mutex<Receiver<Decoded>>,
    output: &SyncSender<Upscaled>,
    events: &Sender<Event>,
) {
    let work = shared.work;
    while let Some(Decoded { index, picture }) = next(input) {
        if shared.over() {
            continue;
        }
        let Picture { mut pixels, meta } = picture;
        // Judged once, from the source, also for two passes.
        let recipe = match &work.models {
            Models::Mixture { effort, .. } => Some(mix::recipe(*effort, AUTO_ID, &pixels)),
            Models::One(_) => None,
        };
        for pass in 1..=work.passes {
            shared.running(events, index, pass, 0.0);
            let (size, tta) = pass_size(work.size, work.tta, pass, work.passes);
            let options = Options {
                size,
                tile: work.tile,
                tta,
                gpu: gpu.to_string(),
                keep_alpha: work.format.keeps_transparency(),
            };
            let mut report = |progress| {
                if let Progress::Fraction(f) = progress {
                    shared.running(events, index, pass, f64::from(f));
                }
            };
            let (app, job) = (shared.app, shared.job);
            let result = match (&work.models, &recipe) {
                (Models::Mixture { custom, .. }, Some(recipe)) => mix::picture(
                    app,
                    job,
                    &pixels,
                    recipe,
                    custom.as_deref(),
                    &options,
                    &mut report,
                ),
                (Models::One(model), _) => {
                    app.upscalers
                        .picture(job, &pixels, model, &options, &mut report)
                }
                (Models::Mixture { .. }, None) => Err(Error::failed("No recipe.")),
            };
            match result {
                Ok(result) => pixels = result,
                Err(error) => return shared.fail(events, error),
            }
        }
        let done = Upscaled {
            index,
            pixels,
            meta,
        };
        if output.send(done).is_err() {
            return;
        }
    }
}

/// Write a picture for an external program, as `picture` of the engine would
/// prepare it.
fn stage(mut pixels: Pixels, keep_alpha: bool, file: &Path) -> Result<()> {
    if keep_alpha {
        if pixels.has_alpha() {
            bleed_transparent_pixels(&mut pixels.rgba, pixels.width, pixels.height);
        }
    } else {
        pixels.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    let save = Save {
        format: ImageFormat::Png,
        compression: 0,
        png_level: None,
        meta: Metadata::default(),
        face: None,
        face_required: false,
    };
    let bytes = super::write::encode(&pixels, &save)?;
    Ok(std::fs::write(file, bytes)?)
}

struct Staged {
    index: usize,
    name: String,
    meta: Metadata,
    size: (u32, u32),
}

/// One start of the program per pass for a group of staged pictures.
fn run_group(
    shared: &Shared,
    model: &ModelSpec,
    tools: &Tools,
    folder: &Path,
    group: &[Staged],
    tile: &mut u32,
    events: &Sender<Event>,
) -> Result<PathBuf> {
    let work = shared.work;
    let mut input = folder.join("in");
    for pass in 1..=work.passes {
        let output = folder.join(format!("pass{pass}"));
        std::fs::create_dir_all(&output)?;
        let (size, tta) = pass_size(work.size, work.tta, pass, work.passes);
        let threads = work.threads.clone().unwrap_or_else(|| {
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            fallback::thread_count(group.len(), cpus)
        });
        let request = External {
            input,
            output: output.clone(),
            model: model.clone(),
            format: ImageFormat::Png,
            size,
            compression: 0,
            tile: *tile,
            tta,
            gpu: work.gpu.clone(),
            threads: Some(threads),
        };
        let mut done = 0;
        shared.running(events, group[0].index, pass, 0.0);
        *tile = fallback::run(tools, shared.job, &request, &mut |event| {
            let index = group[done.min(group.len() - 1)].index;
            match event {
                fallback::Event::Percent(p) => {
                    shared.running(events, index, pass, f64::from(p) / 100.0)
                }
                fallback::Event::Successful => {
                    shared.running(events, index, pass, 1.0);
                    done += 1;
                }
                fallback::Event::Retry { tile } => {
                    done = 0;
                    let _ = events.send(Event::Warning(format!(
                        "The GPU ran out of memory (vkAllocateMemory failed). Retrying batch \
                         pass {pass}/{} with a smaller tile size ({tile}px)...",
                        work.passes
                    )));
                }
                fallback::Event::Resizing | fallback::Event::Text(_) => {}
            }
        })?;
        input = output;
    }
    Ok(input)
}

/// The size the settings ask for, where the program did not make it itself.
fn sized(pixels: Pixels, source: (u32, u32), size: Size, passes: u32) -> Result<Pixels> {
    let (width, height) = match size {
        Size::Native => return Ok(pixels),
        Size::Scale(scale) => {
            let times = scale.saturating_pow(passes);
            (
                source.0.saturating_mul(times),
                source.1.saturating_mul(times),
            )
        }
        // The first pass keeps the shape, so the source says the height.
        Size::Width(_) => size.target(source.0, source.1, 1),
    };
    pixels.resize(width, height)
}

fn external(
    shared: &Shared,
    model: &ModelSpec,
    temp: &TempDirs,
    input: &Mutex<Receiver<Decoded>>,
    output: &SyncSender<Upscaled>,
    events: &Sender<Event>,
) {
    let work = shared.work;
    let tools = shared.app.upscalers.tools();
    let keep_alpha = work.format.keeps_transparency();
    let mut tile = work.tile;
    loop {
        let group = (|| -> Result<bool> {
            let folder = temp.create(&work.temp, "batch-")?;
            let staging = folder.path().join("in");
            std::fs::create_dir(&staging)?;
            let mut group = Vec::new();
            while group.len() < GROUP && !shared.over() {
                let Some(Decoded { index, picture }) = next(input) else {
                    break;
                };
                let name = format!("{:05}.png", group.len());
                let size = (picture.pixels.width, picture.pixels.height);
                stage(picture.pixels, keep_alpha, &staging.join(&name))?;
                group.push(Staged {
                    index,
                    name,
                    meta: picture.meta,
                    size,
                });
            }
            if group.is_empty() || shared.over() {
                return Ok(false);
            }
            let results = run_group(
                shared,
                model,
                &tools,
                folder.path(),
                &group,
                &mut tile,
                events,
            )?;
            for staged in group {
                let file = results.join(&staged.name);
                if !file.is_file() {
                    return Err(Error::failed(
                        "The upscaler finished without creating an output file.",
                    ));
                }
                let pixels = sized(read(&file)?.pixels, staged.size, work.size, work.passes)?;
                let done = Upscaled {
                    index: staged.index,
                    pixels,
                    meta: staged.meta,
                };
                if output.send(done).is_err() {
                    return Ok(false);
                }
            }
            Ok(true)
        })();
        match group {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => {
                shared.fail(events, error);
                break;
            }
        }
    }
    // Let the readers finish.
    while next(input).is_some() {}
}

fn writer(
    shared: &Shared,
    input: &Mutex<Receiver<Upscaled>>,
    face_broken: &AtomicBool,
    events: &Sender<Event>,
) {
    let work = shared.work;
    while let Some(done) = next(input) {
        if shared.over() {
            continue;
        }
        let item = &shared.items[done.index];
        let settings = Save {
            format: work.format,
            compression: work.compression,
            png_level: None,
            meta: done.meta.kept(work.copy_metadata),
            face: work.face.filter(|_| !face_broken.load(Ordering::SeqCst)),
            face_required: work.face_required,
        };
        match save(
            shared.app,
            shared.job,
            &done.pixels,
            &item.output,
            &settings,
        ) {
            Ok(mut saved) => {
                // The reason is the same for every picture, so it is said once.
                if saved.face_warning.is_some() && face_broken.swap(true, Ordering::SeqCst) {
                    saved.face_warning = None;
                }
                if let Some(Err(error)) = item.record.as_ref().map(Resolved::record) {
                    shared
                        .app
                        .log(&format!("Could not record the result: {error}"));
                }
                let _ = events.send(Event::Saved(saved));
                let _ = events.send(Event::Tick(Tick::Finished {
                    index: done.index,
                    written: true,
                }));
            }
            Err(error) => shared.fail(events, error),
        }
    }
}

/// Upscale all `items`. Pictures that cannot be read are returned with the
/// reason; every other error ends the run.
pub(crate) fn upscale_all(
    run: &mut Run,
    work: &Work,
    items: &[Item],
    tick: &mut dyn FnMut(&mut Run, Tick),
) -> Result<Vec<(usize, String)>> {
    run.job.check()?;
    // The models of a mixture are the app's own, which run one by one.
    let external_model = match &work.models {
        Models::One(model)
            if model.runtime == Runtime::Python
                || matches!(model.graph_scale(), Err(Error::Unsupported(_))) =>
        {
            Some(model)
        }
        _ => None,
    };
    // One worker per GPU of the setting.
    let gpus: Vec<String> = work
        .gpu
        .split(',')
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    let gpus = if gpus.is_empty() {
        vec![String::new()]
    } else {
        gpus
    };
    let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut parts = work
        .threads
        .as_deref()
        .unwrap_or_default()
        .split(':')
        .map(|p| p.trim().parse::<usize>().ok());
    let readers = parts.next().flatten().unwrap_or(2).clamp(1, 4);
    let writers = parts.nth(1).flatten().unwrap_or(cpus / 2).clamp(1, 4);

    let shared = Shared {
        app: run.app,
        job: run.job,
        work,
        items,
        abort: AtomicBool::new(false),
    };
    let temp = run.app.temp.clone();
    let todo = Mutex::new(0..items.len());
    let face_broken = AtomicBool::new(false);
    let mut unreadable = Vec::new();
    let mut failure = None;
    std::thread::scope(|scope| {
        let (events, received) = channel();
        let (decoded, decoded_in) = sync_channel::<Decoded>(1);
        let (upscaled, upscaled_in) = sync_channel::<Upscaled>(1);
        let decoded_in = Arc::new(Mutex::new(decoded_in));
        let upscaled_in = Arc::new(Mutex::new(upscaled_in));
        for _ in 0..readers {
            let (decoded, events) = (decoded.clone(), events.clone());
            let (shared, todo) = (&shared, &todo);
            scope.spawn(move || {
                while !shared.over() {
                    let Some(index) = lock(todo).next() else {
                        break;
                    };
                    match read(&shared.items[index].input) {
                        Ok(picture) => {
                            if decoded.send(Decoded { index, picture }).is_err() {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = events.send(Event::Unreadable(index, error.to_string()));
                        }
                    }
                }
            });
        }
        drop(decoded);
        for gpu in gpus.iter().take(if external_model.is_some() {
            1
        } else {
            gpus.len()
        }) {
            let (input, output) = (decoded_in.clone(), upscaled.clone());
            let (events, shared, temp) = (events.clone(), &shared, &temp);
            scope.spawn(move || match external_model {
                Some(model) => external(shared, model, temp, &input, &output, &events),
                None => engine(shared, gpu, &input, &output, &events),
            });
        }
        // Readers must see it when the last GPU worker gives up.
        drop(decoded_in);
        drop(upscaled);
        for _ in 0..writers {
            let input = upscaled_in.clone();
            let (events, shared, face_broken) = (events.clone(), &shared, &face_broken);
            scope.spawn(move || writer(shared, &input, face_broken, &events));
        }
        drop(upscaled_in);
        drop(events);
        for event in received {
            match event {
                Event::Tick(event) => tick(run, event),
                Event::Unreadable(index, why) => {
                    unreadable.push((index, why));
                    tick(
                        run,
                        Tick::Finished {
                            index,
                            written: false,
                        },
                    );
                }
                Event::Saved(saved) => super::render::report_saved(run, saved, work.copy_metadata),
                Event::Warning(text) => run.warn(text),
                Event::Fatal(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
    });
    run.job.check()?;
    match failure {
        Some(error) => Err(error),
        None => {
            unreadable.sort();
            Ok(unreadable)
        }
    }
}
