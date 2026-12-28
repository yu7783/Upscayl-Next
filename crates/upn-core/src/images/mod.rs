//! Image jobs: single, double, folder and comic, comparison, region preview,
//! blending, face restoration and animated GIF.
//!
//! The queue and the command line call the plain functions below with a `Run`;
//! the commands of the page (`commands`) use the same ones.
//!
//! None of them checks `App::jobs`, reports done or errors, or notifies: that is
//! the caller's part. All return `Error::Stopped` once the job was stopped
//! (the comparison returns the results it has instead).

mod batch;
mod blend;
mod comic;
mod commands;
mod compare;
mod face;
mod gif;
mod meta;
mod names;
mod pipeline;
mod read;
mod render;
mod write;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::jobs::JobContext;
use crate::types::{FolderProgressInfo, MultiModelProgressInfo, MultiModelResult};
use crate::App;

pub use batch::{run_batch, run_batch_flat};
pub use blend::{blend, BlendDone, BlendRule};
pub use commands::handlers;
pub use compare::{run_compare, trash_files};
pub use face::{face_status, restore_face};
pub use gif::run_gif;
pub use render::{run_cli_image, run_double, run_image, ImageDone};

/// What a job tells while it runs.
#[derive(Debug)]
pub enum Report<'a> {
    /// Progress of the current pass of one picture, 0 to 1. Not sent by batches
    /// for the whole folder; see `Folder`.
    Progress(f32),
    /// A pass of a double upscale of one picture begins (from 1).
    Pass {
        pass: u32,
        total: u32,
    },
    /// The model is done; the result is resized to the requested size.
    Resizing,
    /// Progress of a whole folder.
    Folder(FolderProgressInfo),
    /// One picture of a folder is written.
    Successful,
    /// Progress of a comparison.
    Model(MultiModelProgressInfo),
    /// One model of a comparison is finished.
    Result(&'a MultiModelResult),
    /// An existing result was kept (`run_batch_flat`).
    Skipped(&'a Path),
    /// A comic of `run_batch_flat` is written.
    Saved(&'a Path),
    Warning(String),
    /// Metadata could not be copied; the result is kept.
    MetadataError(String),
}

/// What the functions of this module work with.
pub struct Run<'a> {
    pub app: &'a App,
    pub job: &'a Arc<JobContext>,
    /// The folder of the custom models; `new` takes the one of the settings.
    pub models_dir: Option<PathBuf>,
    pub report: &'a mut dyn FnMut(Report),
    /// A face restoration that fails ends the job (command line).
    pub strict_faces: bool,
}

impl<'a> Run<'a> {
    pub fn new(
        app: &'a App,
        job: &'a Arc<JobContext>,
        report: &'a mut dyn FnMut(Report),
    ) -> Run<'a> {
        Run {
            app,
            job,
            models_dir: app.store.custom_models_path(),
            report,
            strict_faces: false,
        }
    }

    fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.app.log(&format!("⚠️ {text}"));
        (self.report)(Report::Warning(text));
    }
}
