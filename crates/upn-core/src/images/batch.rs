//! A folder, its subfolders, selected files or a comic archive.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::comic::{count_pages, extract_pages, write_comic, Limits};
use super::names;
use super::pipeline::{upscale_all, Item, Models, Tick, Work};
use super::render;
use super::{Report, Run};
use crate::output::{path_key, resolve_output, resolve_path, ResolveOptions, Resolved};
use crate::types::{BatchUpscaylPayload, FolderProgressInfo, ImageFormat};
use crate::{mix, Error, Result};

#[derive(Debug, Default)]
struct Folder {
    /// Relative to the input folder.
    relative: PathBuf,
    images: Vec<String>,
    comics: Vec<String>,
}

/// The folders with something to upscale. Earlier results, `excluded` and links
/// are skipped.
fn collect(
    run: &mut Run,
    input: &Path,
    recursive: bool,
    excluded: &str,
    relative: PathBuf,
    found: &mut Vec<Folder>,
) -> Result<()> {
    run.job.check()?;
    let directory = input.join(&relative);
    let entries = std::fs::read_dir(&directory)
        .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>());
    let mut entries = match entries {
        Ok(entries) => entries,
        Err(error) if relative.as_os_str().is_empty() => return Err(error.into()),
        // One locked subfolder must not end the whole batch.
        Err(error) => {
            run.app.log(&format!(
                "⚠️ Skipping unreadable folder: {} {error}",
                directory.display()
            ));
            return Ok(());
        }
    };
    entries.sort_by_key(|e| e.file_name());
    let mut folder = Folder {
        relative: relative.clone(),
        ..Folder::default()
    };
    let mut below = Vec::new();
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        // A crash can leave a half written result behind: see `output::Staged`.
        if kind.is_file() && !name.starts_with(".upscayl-tmp-") {
            if names::is_folder_image(&name) {
                folder.images.push(name);
            } else if names::is_comic(Path::new(&name)) {
                folder.comics.push(name);
            }
        } else if kind.is_dir()
            && !names::is_generated_folder(&name)
            && path_key(&entry.path()) != excluded
        {
            below.push(relative.join(entry.file_name()));
        }
    }
    if !folder.images.is_empty() || !folder.comics.is_empty() {
        found.push(folder);
    }
    if recursive {
        for child in below {
            collect(run, input, recursive, excluded, child, found)?;
        }
    }
    Ok(())
}

/// Results are named like their sources, so writing into a source folder would
/// replace the originals. Follows links and junctions.
fn assert_separate(input: &Path, output: &Path, folders: &[Folder]) -> Result<()> {
    let identity = |folder: &Path| {
        // Not created yet: the path itself.
        path_key(&std::fs::canonicalize(folder).unwrap_or_else(|_| resolve_path(folder)))
    };
    let sources: HashSet<String> = folders
        .iter()
        .map(|f| identity(&input.join(&f.relative)))
        .collect();
    for folder in folders {
        let target = output.join(&folder.relative);
        if sources.contains(&identity(&target)) {
            return Err(Error::Failed(format!(
                "The output folder must not be a source folder: {}. Choose another output folder.",
                target.display()
            )));
        }
    }
    Ok(())
}

fn require_folder(folder: &Path, kind: &str) -> Result<()> {
    match std::fs::metadata(folder) {
        Err(_) => Err(Error::Failed(format!(
            "The {kind} folder does not exist or cannot be read: {}",
            folder.display()
        ))),
        Ok(meta) if !meta.is_dir() => Err(Error::Failed(format!(
            "The {kind} path is not a folder: {}",
            folder.display()
        ))),
        Ok(_) => Ok(()),
    }
}

/// How far the whole batch is.
struct Count {
    total: usize,
    finished: usize,
    passes: u32,
}

impl Count {
    fn info(&self, pass: u32, done: usize, running: f64) -> FolderProgressInfo {
        let through = (self.finished + done) as f64 + running;
        FolderProgressInfo {
            pass,
            total_passes: self.passes,
            completed: (self.finished + done).min(self.total),
            total: self.total,
            fraction: (through / self.total.max(1) as f64).min(1.0),
        }
    }
}

/// Upscale the pictures of one folder and keep count.
fn upscale_folder(
    run: &mut Run,
    work: &Work,
    items: &[Item],
    count: &Count,
) -> Result<Vec<(usize, String)>> {
    (run.report)(Report::Folder(count.info(1, 0, 0.0)));
    let passes = f64::from(work.passes);
    let mut done = 0;
    let mut running: HashMap<usize, f64> = HashMap::new();
    let mut pass_shown = 1;
    upscale_all(run, work, items, &mut |run, tick| {
        match tick {
            Tick::Running {
                index,
                pass,
                fraction,
            } => {
                running.insert(index, (f64::from(pass - 1) + fraction) / passes);
                pass_shown = pass;
                (run.report)(Report::Progress(fraction as f32));
            }
            Tick::Finished { index, written } => {
                running.remove(&index);
                done += 1;
                if written {
                    (run.report)(Report::Successful);
                }
            }
        }
        let part = running.values().sum();
        (run.report)(Report::Folder(count.info(pass_shown, done, part)));
    })
}

/// The result file of `source` below a fixed name, for the command line: kept
/// when it is there already, unless `overwrite` is set.
fn resolve_flat(
    run: &Run,
    source: &Path,
    target: &Path,
    others: &HashSet<String>,
    overwrite: bool,
) -> Resolved {
    resolve_output(
        &run.app.paths.data,
        target,
        &[source],
        overwrite,
        ResolveOptions {
            is_taken: &|file: &Path| {
                file.file_name()
                    .is_some_and(|n| others.contains(&n.to_string_lossy().to_lowercase()))
            },
            ..ResolveOptions::default()
        },
    )
}

struct Batch {
    input: PathBuf,
    root: PathBuf,
    flat: bool,
    overwrite: bool,
    count: Count,
    succeeded: bool,
    /// Sources of the command line that got no result.
    missing: Vec<String>,
}

impl Batch {
    /// Returns why the first unreadable picture could not be read.
    fn images(&mut self, run: &mut Run, work: &Work, folder: &Folder) -> Result<Option<String>> {
        let source = self.input.join(&folder.relative);
        let target = self.root.join(&folder.relative);
        std::fs::create_dir_all(&target)?;
        let outputs = names::map_outputs(&folder.images, work.format);
        let expected: HashSet<String> = outputs.iter().map(|(_, o)| o.to_lowercase()).collect();
        let mut items = Vec::new();
        for (input, output) in outputs {
            let input = source.join(input);
            let mut output = target.join(output);
            let mut record = None;
            if self.flat {
                let resolved = resolve_flat(run, &input, &output, &expected, self.overwrite);
                output = resolved.file.clone();
                if resolved.reuse {
                    (run.report)(Report::Skipped(&output));
                    self.count.finished += 1;
                    self.succeeded = true;
                    continue;
                }
                record = Some(resolved);
            }
            items.push(Item {
                input,
                output,
                record,
            });
        }
        let unreadable = upscale_folder(run, work, &items, &self.count)?;
        self.count.finished += items.len();
        self.succeeded |= items.len() > unreadable.len();
        let first = unreadable.first().map(|(_, why)| why.clone());
        for (index, why) in unreadable {
            if self.flat {
                let name = items[index].input.file_name().unwrap_or_default();
                self.missing.push(name.to_string_lossy().into_owned());
            }
            run.warn(why);
        }
        Ok(first)
    }

    fn comic(&mut self, run: &mut Run, work: &Work, file: &Path, target: &Path) -> Result<()> {
        let pages_folder = run.app.temp.create(&work.temp, "batch-")?;
        let upscaled_folder = run.app.temp.create(&work.temp, "batch-")?;
        let pages = extract_pages(file, pages_folder.path(), run.job, Limits::default())?;
        let numbered: Vec<String> = pages.iter().map(|(_, n)| n.clone()).collect();
        let names_of: HashMap<&str, &str> = pages
            .iter()
            .map(|(name, numbered)| (numbered.as_str(), name.as_str()))
            .collect();
        let outputs = names::map_outputs(&numbered, work.format);
        let items: Vec<Item> = outputs
            .iter()
            .map(|(input, output)| Item {
                input: pages_folder.path().join(input),
                output: upscaled_folder.path().join(output),
                record: None,
            })
            .collect();
        let unreadable = upscale_folder(run, work, &items, &self.count)?;
        let mut upscaled = HashMap::new();
        for ((input, _), item) in outputs.iter().zip(&items) {
            let name = names_of.get(input.as_str()).copied().unwrap_or(input);
            if !item.output.is_file() {
                if let Some((_, why)) = unreadable.first() {
                    run.app.log(why);
                }
                return Err(Error::Failed(format!(
                    "A page could not be upscaled: {name}"
                )));
            }
            upscaled.insert(name.to_string(), item.output.clone());
        }
        run.job.check()?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_comic(
            file,
            target,
            &upscaled,
            work.format,
            run.job,
            Limits::default(),
        )
    }
}

fn batch(run: &mut Run, settings: &BatchUpscaylPayload, flat: bool) -> Result<PathBuf> {
    let image = &settings.image;
    // An empty path would silently be the current folder.
    if image.output_path.trim().is_empty() {
        return Err(Error::failed(
            "Please choose an output folder before starting a batch upscale.",
        ));
    }
    let input = resolve_path(Path::new(&settings.batch_folder_path));
    let base = resolve_path(Path::new(&image.output_path));
    let single = names::is_comic(&input) && input.is_file();
    let input_dir = match input.parent() {
        Some(parent) if single => parent.to_path_buf(),
        _ => input.clone(),
    };
    require_folder(&input_dir, "input")?;
    if flat {
        std::fs::create_dir_all(&base)?;
    }
    require_folder(&base, "output")?;
    let format = ImageFormat::parse(&image.save_image_as);
    let root = if flat {
        base.clone()
    } else {
        base.join(names::batch_folder(image, format))
    };

    let mut folders = Vec::new();
    if single {
        folders.push(Folder {
            comics: input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .into_iter()
                .collect(),
            ..Folder::default()
        });
    } else {
        let recursive = settings.include_subfolders && settings.files.is_none();
        let excluded = path_key(&root);
        collect(
            run,
            &input_dir,
            recursive,
            &excluded,
            PathBuf::new(),
            &mut folders,
        )?;
        if let Some(files) = &settings.files {
            let wanted: HashSet<&String> = files.iter().collect();
            folders.retain(|f| f.relative.as_os_str().is_empty());
            for folder in &mut folders {
                folder.images.retain(|name| wanted.contains(name));
                folder.comics.clear();
            }
        }
    }
    assert_separate(&input_dir, &root, &folders)?;

    let mut pages = HashMap::new();
    let mut total = 0;
    for folder in &folders {
        total += folder.images.len();
        for comic in &folder.comics {
            run.job.check()?;
            let file = input_dir.join(&folder.relative).join(comic);
            let count = match count_pages(&file) {
                Ok(count) => count,
                Err(error) => {
                    let message = format!("Could not read {comic}: {error}");
                    if single {
                        return Err(Error::Failed(message));
                    }
                    run.warn(message);
                    0
                }
            };
            pages.insert(file, count);
            total += count;
        }
    }
    if total == 0 {
        let input = input.display();
        if flat && single {
            return Err(Error::Failed(format!(
                "No PNG, JPG or WebP pages were found in: {input}"
            )));
        }
        return Err(Error::Failed(if flat {
            format!("No PNG, JPG, WebP or CBZ files were found in: {input}")
        } else {
            let hint = if single || settings.include_subfolders {
                ""
            } else {
                ". Turn on subfolders if the images are inside other folders."
            };
            format!("No PNG, JPG or WebP images were found in: {input}{hint}")
        }));
    }

    let passes = if settings.double_upscale { 2 } else { 1 };
    let models = if mix::mixes(image.effort, &image.model) {
        Models::Mixture {
            effort: image.effort,
            custom: run.models_dir.clone(),
        }
    } else {
        Models::One(render::model(run, &image.model)?)
    };
    // Preferably on the output volume.
    let beside = base.join(".upscayl-tmp");
    let temp = if std::fs::create_dir_all(&beside).is_ok() {
        beside.clone()
    } else {
        run.app.paths.temp.clone()
    };
    let work = Work {
        models,
        size: render::size(image),
        passes,
        tile: image.tile_size,
        tta: image.tta_mode,
        gpu: image.gpu_id.clone(),
        format,
        compression: image.compression,
        copy_metadata: image.copy_metadata,
        face: image.face_restore.then_some(image.face_restore_strength),
        face_required: run.strict_faces,
        threads: image.threads.clone(),
        temp,
    };
    let mut batch = Batch {
        input: input_dir,
        root: root.clone(),
        flat,
        overwrite: image.overwrite,
        count: Count {
            total,
            finished: 0,
            passes,
        },
        succeeded: false,
        missing: Vec::new(),
    };
    let result = batch.run_all(run, &work, &folders, &pages, single);
    // Kept while another job uses it.
    let _ = std::fs::remove_dir(&beside);
    run.job.check()?;
    if !batch.missing.is_empty() {
        return Err(Error::Failed(format!(
            "No output file was created for: {}",
            batch.missing.join(", ")
        )));
    }
    result.map(|()| root)
}

impl Batch {
    fn run_all(
        &mut self,
        run: &mut Run,
        work: &Work,
        folders: &[Folder],
        pages: &HashMap<PathBuf, usize>,
        single: bool,
    ) -> Result<()> {
        let mut last_error = None;
        for folder in folders {
            run.job.check()?;
            if !folder.images.is_empty() {
                if let Some(why) = self.images(run, work, folder)? {
                    last_error = Some(Error::Failed(why));
                }
            }
            let expected: HashSet<String> =
                folder.comics.iter().map(|c| c.to_lowercase()).collect();
            for comic in &folder.comics {
                let file = self.input.join(&folder.relative).join(comic);
                let count = pages.get(&file).copied().unwrap_or(0);
                if count == 0 {
                    continue;
                }
                let after = self.count.finished + count;
                let mut target = self.root.join(&folder.relative).join(comic);
                let mut record = None;
                if self.flat {
                    let resolved = resolve_flat(run, &file, &target, &expected, self.overwrite);
                    target = resolved.file.clone();
                    if resolved.reuse {
                        (run.report)(Report::Skipped(&target));
                        self.count.finished = after;
                        self.succeeded = true;
                        continue;
                    }
                    record = Some(resolved);
                }
                match self.comic(run, work, &file, &target) {
                    Ok(()) => {
                        if self.flat {
                            (run.report)(Report::Saved(&target));
                        }
                        self.succeeded = true;
                        if let Some(Err(error)) = record.as_ref().map(Resolved::record) {
                            run.app
                                .log(&format!("Could not record the result: {error}"));
                        }
                    }
                    // One damaged book must not end a batch of many.
                    Err(error) if !run.job.stopped() && !single => {
                        let message = format!("{comic}: {error}");
                        run.warn(message.clone());
                        last_error = Some(Error::Failed(message));
                    }
                    Err(error) => return Err(error),
                }
                self.count.finished = after;
            }
        }
        run.job.check()?;
        match last_error {
            Some(error) if !self.succeeded => Err(error),
            _ => Ok(()),
        }
    }
}

/// Upscale a folder, optionally with its subfolders, or a comic archive, into a
/// folder named after the settings. Returns that folder.
pub fn run_batch(run: &mut Run, settings: &BatchUpscaylPayload) -> Result<PathBuf> {
    batch(run, settings, false)
}

/// The batch of the command line: straight into the output folder, and results
/// that are there already are kept (`Report::Skipped`) unless `overwrite` is
/// set.
pub fn run_batch_flat(run: &mut Run, settings: &BatchUpscaylPayload) -> Result<PathBuf> {
    batch(run, settings, true)
}
