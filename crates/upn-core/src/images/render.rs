//! One picture through its models, once or twice, and the single and double
//! upscale of the main button.

use std::path::{Path, PathBuf};

use super::meta::Metadata;
use super::names;
use super::read::{read, Picture};
use super::write::{save, Save, Saved};
use super::{Report, Run};
use crate::effort::Recipe;
use crate::models::{self, ModelSpec};
use crate::output::{resolve_output, resolve_path, ResolveOptions, Resolved};
use crate::types::{ImageFormat, ImageUpscaylPayload};
use crate::upscale::{Options, Progress, Size};
use crate::{mix, App, Error, Pixels, Result};

/// The size that the settings choose.
pub(crate) fn size(settings: &ImageUpscaylPayload) -> Size {
    match settings.custom_width {
        Some(width) if settings.use_custom_width => Size::Width(width),
        _ => Size::Scale(settings.scale),
    }
}

/// Size and TTA of one pass. The first pass of a double upscale runs without TTA
/// and, with a custom width, at the scale of the model.
pub(crate) fn pass_size(size: Size, tta: bool, pass: u32, passes: u32) -> (Size, bool) {
    if pass == passes {
        return (size, tta);
    }
    let size = match size {
        Size::Width(_) => Size::Native,
        size => size,
    };
    (size, false)
}

pub(crate) fn model(run: &Run, id: &str) -> Result<ModelSpec> {
    models::locate(id, run.models_dir.as_deref(), &run.app.paths)
}

/// The picture as the recipe says, one or two passes. `retry` gives the warning
/// for a smaller tile size.
pub(crate) fn render(
    run: &mut Run,
    image: &Pixels,
    recipe: &Recipe,
    settings: &ImageUpscaylPayload,
    double: bool,
    retry: &dyn Fn(u32) -> String,
) -> Result<Pixels> {
    let passes = if double { 2 } else { 1 };
    let format = ImageFormat::parse(&settings.save_image_as);
    let mut result: Option<Pixels> = None;
    for pass in 1..=passes {
        if double {
            (run.report)(Report::Pass {
                pass,
                total: passes,
            });
            if pass > 1 {
                (run.report)(Report::Progress(0.0));
            }
        }
        let (size, tta) = pass_size(size(settings), settings.tta_mode, pass, passes);
        let options = Options {
            size,
            tile: settings.tile_size,
            tta,
            gpu: settings.gpu_id.clone(),
            keep_alpha: format.keeps_transparency(),
        };
        let app = run.app;
        let job = run.job;
        let report = &mut *run.report;
        let next = mix::picture(
            app,
            job,
            result.as_ref().unwrap_or(image),
            recipe,
            run.models_dir.as_deref(),
            &options,
            &mut |progress| match progress {
                Progress::Fraction(f) => report(Report::Progress(f)),
                Progress::Resizing => report(Report::Resizing),
                Progress::Retry { tile } => {
                    let text = retry(tile);
                    if !text.is_empty() {
                        report(Report::Warning(text));
                    }
                }
            },
        )?;
        result = Some(next);
    }
    result.ok_or_else(|| Error::failed("Nothing was upscaled."))
}

/// What goes into a result of `source`.
pub(crate) fn save_settings(source: &Metadata, settings: &ImageUpscaylPayload) -> Save {
    Save {
        format: ImageFormat::parse(&settings.save_image_as),
        compression: settings.compression,
        png_level: None,
        meta: source.kept(settings.copy_metadata),
        face: settings
            .face_restore
            .then_some(settings.face_restore_strength),
        face_required: false,
    }
}

/// Pass on what `save` could not do. Version 2 told about metadata only when all
/// of it was to be copied.
pub(crate) fn report_saved(run: &mut Run, saved: Saved, copy_all: bool) {
    if let Some(warning) = saved.face_warning {
        run.warn(warning);
    }
    if let Some(error) = saved.metadata_error {
        run.app.log(&format!("❌ Error copying metadata: {error}"));
        if copy_all {
            (run.report)(Report::MetadataError(error));
        }
    }
}

/// Where the result of a single or double upscale goes.
pub(crate) struct Plan {
    pub image: PathBuf,
    pub out: Resolved,
    pub double: bool,
}

/// A double upscale always writes its file; a single one keeps the result of the
/// same picture unless `overwrite` is set.
pub(crate) fn plan(app: &App, settings: &ImageUpscaylPayload, double: bool) -> Plan {
    let image = resolve_path(Path::new(&settings.image_path));
    let folder = resolve_path(Path::new(&settings.output_path));
    let base = folder.join(names::result_name(
        &image,
        &settings.model,
        settings,
        double,
    ));
    let out = resolve_output(
        &app.paths.data,
        &base,
        &[&image],
        double || settings.overwrite,
        ResolveOptions::default(),
    );
    Plan { image, out, double }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDone {
    pub output: PathBuf,
    /// The result was already there and was not made again.
    pub reused: bool,
}

pub(crate) fn execute(
    run: &mut Run,
    settings: &ImageUpscaylPayload,
    plan: Plan,
) -> Result<ImageDone> {
    let output = plan.out.file.clone();
    if plan.out.reuse {
        return Ok(ImageDone {
            output,
            reused: true,
        });
    }
    let Picture { pixels, meta } = read(&plan.image)?;
    let recipe = mix::recipe(settings.effort, &settings.model, &pixels);
    let result = render(run, &pixels, &recipe, settings, plan.double, &|tile| {
        format!(
            "The GPU ran out of memory (vk Allocated memory failed). \
             Retrying with a smaller tile size ({tile}px)..."
        )
    })?;
    let mut wanted = save_settings(&meta, settings);
    wanted.face_required = run.strict_faces;
    let saved = save(run.app, run.job, &result, &output, &wanted)?;
    report_saved(run, saved, settings.copy_metadata);
    if let Err(error) = plan.out.record() {
        run.app
            .log(&format!("Could not record the result: {error}"));
    }
    Ok(ImageDone {
        output,
        reused: false,
    })
}

/// One picture as the command line does it: the same name, but an existing
/// result of a double upscale is kept too unless `overwrite` is set.
pub fn run_cli_image(
    run: &mut Run,
    settings: &ImageUpscaylPayload,
    double: bool,
) -> Result<ImageDone> {
    let mut plan = plan(run.app, settings, double);
    if double && !settings.overwrite {
        // A double upscale plans to overwrite, so its file is the base name.
        plan.out = resolve_output(
            &run.app.paths.data,
            &plan.out.file,
            &[&plan.image],
            false,
            ResolveOptions::default(),
        );
    }
    execute(run, settings, plan)
}

/// Upscale one picture to the name version 2 gives it.
pub fn run_image(run: &mut Run, settings: &ImageUpscaylPayload) -> Result<ImageDone> {
    let plan = plan(run.app, settings, false);
    execute(run, settings, plan)
}

/// Upscale one picture twice. Always replaces the earlier result.
pub fn run_double(run: &mut Run, settings: &ImageUpscaylPayload) -> Result<ImageDone> {
    let plan = plan(run.app, settings, true);
    execute(run, settings, plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effort::Effort;
    use crate::testing::{self, TempFolder};

    #[test]
    fn a_level_keeps_only_its_own_result() {
        let folder = TempFolder::new("effort-names");
        let (app, _host) = testing::app(folder.path());
        let settings = ImageUpscaylPayload {
            image_path: folder.path().join("in.png").to_string_lossy().into_owned(),
            output_path: folder.path().to_string_lossy().into_owned(),
            model: "orca-sr-auto-x2".into(),
            effort: Effort::High,
            ..Default::default()
        };
        // Results of medium (the resolved model) and of xhigh.
        for name in ["digital-art-4x", "orca-sr-auto-x2", "orca-sr-auto-x2-xhigh"] {
            let file = folder.path().join(format!("in_upscayl_4x_{name}.png"));
            std::fs::write(file, "x").unwrap();
        }
        let high = plan(&app, &settings, false);
        assert!(!high.out.reuse);
        assert!(high
            .out
            .file
            .ends_with("in_upscayl_4x_orca-sr-auto-x2-high.png"));
        std::fs::write(&high.out.file, "x").unwrap();
        assert!(plan(&app, &settings, false).out.reuse);
        assert_eq!(
            names::batch_folder(&settings, ImageFormat::Png),
            "upscayl_png_orca-sr-auto-x2-high_4x"
        );
    }
}
