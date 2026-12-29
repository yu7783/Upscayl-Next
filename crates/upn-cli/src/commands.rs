//! What the commands do.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use upn_core::content::Shares;
use upn_core::effort::{self, Effort};
use upn_core::fallback::Tools;
use upn_core::images::{self, BlendRule, Report, Run};
use upn_core::jobs::{JobContext, JobKind};
use upn_core::output::{rename, resolve_path};
use upn_core::process::find_executable;
use upn_core::types::{
    BatchUpscaylPayload, BlendImagesPayload, ImageUpscaylPayload, VideoProgressInfo,
    VideoUpscaylPayload,
};
use upn_core::{channels, content, family, video, App};

use crate::parser::{Args, Command};
use crate::{complain, say, Failure};

type Done = Result<(), Failure>;

/// The bundled models as `common/models-list.ts` offers them; a test keeps the
/// two equal.
const MODELS: [&str; 7] = [
    "upscayl-standard-4x",
    "upscayl-lite-4x",
    "high-fidelity-4x",
    "remacri-4x",
    "ultramix-balanced-4x",
    "ultrasharp-4x",
    "digital-art-4x",
];

const NO_BINARY: &str = "Error: upscayl-bin executable not found. Set UPSCAYL_BIN or run from an \
                         Upscayl-Next installation.";

pub(crate) fn models(search: Option<&str>) {
    let query = search.unwrap_or_default().trim().to_lowercase();
    say("Bundled Models:");
    for id in MODELS {
        if id.to_lowercase().contains(&query) {
            say(format_args!("  - {id}"));
        }
    }
    say("\nDownloadable Catalog Models:");
    let entries: Vec<Value> = serde_json::from_str(upn_core::tools::CATALOG).unwrap_or_default();
    for entry in entries {
        let text = |key: &str| entry[key].as_str().unwrap_or_default();
        let tags: Vec<&str> = entry["tags"]
            .as_array()
            .map(|tags| tags.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut searched = vec![
            text("id"),
            text("name"),
            text("description"),
            text("engine"),
        ];
        searched.extend(&tags);
        if !searched.join(" ").to_lowercase().contains(&query) {
            continue;
        }
        say(format_args!(
            "  - {} ({}, {}x, ~{}MB) [{}]",
            text("id"),
            text("engine"),
            entry["scale"],
            entry["sizeMB"],
            tags.join(", ")
        ));
    }
}

/// `value` as a path or the name of a program on PATH.
fn program(value: &str, cwd: &Path) -> Option<PathBuf> {
    if value.contains(['/', '\\']) {
        Some(resolve_path(&cwd.join(value)))
    } else {
        find_executable(value)
    }
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The command line calls its FFmpeg variables differently from the app. Before
/// any thread is started.
pub(crate) fn use_environment(cwd: &Path) {
    for (ours, theirs) in [
        ("FFMPEG_PATH", "UPSCAYL_FFMPEG_PATH"),
        ("FFPROBE_PATH", "UPSCAYL_FFPROBE_PATH"),
    ] {
        if let Some(path) = variable(ours).and_then(|value| program(&value, cwd)) {
            std::env::set_var(theirs, path);
        }
    }
}

/// `UPSCAYL_BIN`, the one of the installation, then PATH.
fn use_binary(app: &App, cwd: &Path) {
    let name = format!("upscayl-bin{}", std::env::consts::EXE_SUFFIX);
    let chosen = variable("UPSCAYL_BIN")
        .and_then(|value| program(&value, cwd))
        .filter(|path| path.is_file());
    if chosen.is_none() && app.paths.bin_dir().join(&name).is_file() {
        return;
    }
    let mut tools = Tools::find(&app.paths);
    tools.upscayl_bin = chosen.or_else(|| find_executable("upscayl-bin"));
    app.upscalers.set_tools(tools);
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The paths of the command line, absolute.
struct Places<'a> {
    cwd: &'a Path,
}

impl Places<'_> {
    fn of(&self, path: &str) -> PathBuf {
        resolve_path(&self.cwd.join(path))
    }

    /// Both of "-i" and "-o", or the usage text.
    fn pair(&self, args: &Args, usage: &str) -> Result<(PathBuf, PathBuf), Failure> {
        match (&args.input, &args.output) {
            (Some(input), Some(output)) => Ok((self.of(input), self.of(output))),
            _ => Err(Failure::Usage(usage.into())),
        }
    }
}

/// The settings that the page would send.
fn settings(args: &Args, input: &Path, output: &Path, model: &str) -> ImageUpscaylPayload {
    ImageUpscaylPayload {
        image_path: text(input),
        output_path: text(output),
        scale: args.scale,
        model: model.to_string(),
        gpu_id: args.gpu.clone(),
        save_image_as: args.format.clone(),
        overwrite: args.overwrite,
        compression: args.compression,
        custom_width: args.width,
        use_custom_width: args.width.is_some(),
        tile_size: args.tile,
        tta_mode: args.tta,
        threads: args.threads.clone(),
        effort: args.effort.unwrap_or_default(),
        face_restore: args.face_restore,
        face_restore_strength: args.face_strength,
        ..ImageUpscaylPayload::default()
    }
}

/// Run `work` with a job and the reports of the image functions.
fn with_run<T>(
    app: &App,
    args: &Args,
    places: &Places,
    work: impl FnOnce(&mut Run) -> upn_core::Result<T>,
) -> Result<T, Failure> {
    let job = app.jobs.start(JobKind::Interactive);
    let mut report = |message: Report| match message {
        Report::Skipped(file) => skipped(file),
        Report::Saved(file) => say(format_args!("Saved: {}", file.display())),
        Report::Warning(warning) => complain(format_args!("Warning: {warning}")),
        Report::MetadataError(error) => {
            complain(format_args!("Warning: Could not copy metadata: {error}"));
        }
        _ => {}
    };
    let mut run = Run::new(app, &job, &mut report);
    run.models_dir = args.models_dir.as_deref().map(|dir| places.of(dir));
    run.strict_faces = true;
    let result = work(&mut run);
    app.jobs.finish(&job);
    Ok(result?)
}

fn skipped(file: &Path) {
    say(format_args!(
        "Skipped, already exists (use --overwrite): {}",
        file.display()
    ));
}

/// The face restoration of the command line must work or the run does not start.
fn require_faces(app: &App, args: &Args) -> Done {
    if args.face_restore && !images::face_status(app).available {
        return Err(Failure::Run(
            "Error: --face-restore needs GFPGAN. Run `npm run native:setup` first \
             (see native/README.md)."
                .into(),
        ));
    }
    Ok(())
}

pub(crate) fn run(app: &Arc<App>, args: &Args, cwd: &Path) -> Done {
    let places = Places { cwd };
    app.store
        .set_custom_models(args.models_dir.as_deref().map(|dir| places.of(dir)));
    if args.command != Command::Blend {
        use_binary(app, cwd);
    }
    let result = match args.command {
        Command::Image => image(app, args, &places),
        Command::Batch => batch(app, args, &places),
        Command::Compare => compare(app, args, &places),
        Command::Video => one_video(app, args, &places),
        Command::Blend => blend(app, args, &places),
        // Answered without the core.
        Command::Models | Command::Help | Command::Version => Ok(()),
    };
    result.map_err(|failure| match failure {
        Failure::Run(message) if message.contains("upscayl-bin was not found") => {
            Failure::Run(NO_BINARY.into())
        }
        other => other,
    })
}

/// Used by the app too when a file cannot be looked at.
const AUTO_FALLBACK: &str = "upscayl-standard-4x";

/// "Auto" looks at the input and says which bundled model it takes; any other
/// model is returned as it is. The levels that mix keep "Auto": the core looks
/// at each picture itself.
fn picture_model(app: &Arc<App>, model: &str, effort: Option<Effort>, input: &Path) -> String {
    if model != family::AUTO_ID {
        return model.to_string();
    }
    let effort = effort.unwrap_or_default();
    if effort.mixes() {
        say_mixture(app, effort, input);
        return model.to_string();
    }
    let chosen = content::picture_model(input, effort).unwrap_or_else(|error| {
        complain(format_args!("Warning: {error}"));
        AUTO_FALLBACK.to_string()
    });
    say(format_args!("Automatic model: {chosen}"));
    chosen
}

/// Which models will run, as far as that is known before the job.
fn say_mixture(app: &Arc<App>, effort: Effort, input: &Path) {
    let comic = input
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cbz"));
    if input.is_dir() || comic {
        say("Automatic model: chosen for each picture");
        return;
    }
    let payload = json!({"path": input, "effort": effort});
    let shares = app
        .invoke(channels::ANALYZE_MEDIA, payload)
        .map(|answer| answer["shares"].clone())
        .and_then(|shares| serde_json::from_value::<[f32; 3]>(shares).map_err(|e| e.to_string()));
    match shares {
        Ok([real, anime, text]) => {
            let shares = Shares { real, anime, text };
            let models: Vec<String> = effort::picture_recipe(effort, family::AUTO_ID, &shares)
                .parts
                .into_iter()
                .map(|part| part.model)
                .collect();
            say(format_args!("Automatic model: {}", models.join(" + ")));
        }
        // The job itself goes on, and says what is wrong with the file.
        Err(error) => complain(format_args!("Warning: {error}")),
    }
}

/// The same for a video, where the drawn scenes are only found while it runs.
fn say_video_mixture(effort: Effort, model: &str) {
    let plan = effort::video_plan(effort, model);
    if plan.anime == 0 && !plan.mirror && !plan.restore {
        return;
    }
    let mut line = format!("Automatic model: {}", family::CORE_ID);
    if plan.anime > 0 {
        line += &format!(", drawn scenes mixed with {}", effort::ANIME_VIDEO_ID);
    }
    if plan.restore {
        line += ", other scenes with colours brought closer to the input";
    }
    if plan.mirror {
        line += ", each frame also mirrored";
    }
    say(line);
}

/// One picture through one model, and the line about it.
fn upscale(app: &App, args: &Args, places: &Places, files: (&Path, &Path), model: &str) -> Done {
    let (input, output) = files;
    let settings = settings(args, input, output, model);
    let done = with_run(app, args, places, |run| {
        images::run_cli_image(run, &settings, args.double)
    })?;
    if done.reused {
        skipped(&done.output);
    } else if args.command == Command::Compare {
        say(format_args!("  -> {}", done.output.display()));
    } else {
        say(format_args!("Saved: {}", done.output.display()));
    }
    Ok(())
}

fn image(app: &Arc<App>, args: &Args, places: &Places) -> Done {
    let (input, output) = places.pair(
        args,
        "Usage: upscayl-next image -i <file> -o <outputDir> [options]",
    )?;
    require_faces(app, args)?;
    std::fs::create_dir_all(&output)?;
    let model = picture_model(app, &args.model, args.effort, &input);
    upscale(app, args, places, (&input, &output), &model)
}

fn compare(app: &Arc<App>, args: &Args, places: &Places) -> Done {
    let usage = "Usage: upscayl-next compare -i <file> -o <outputDir> --models m1,m2,...";
    let (input, output) = places.pair(args, usage)?;
    if args.models.len() < 2 {
        return Err(Failure::Usage(usage.into()));
    }
    require_faces(app, args)?;
    std::fs::create_dir_all(&output)?;
    // Entries that come to the same model would write the same file.
    let mut done = HashSet::new();
    for model in &args.models {
        let model = picture_model(app, model, args.effort, &input);
        if !done.insert(model.clone()) {
            say(format_args!("Already run in this comparison: {model}"));
            continue;
        }
        say(format_args!("Running model: {model}..."));
        upscale(app, args, places, (&input, &output), &model)?;
    }
    Ok(())
}

fn batch(app: &Arc<App>, args: &Args, places: &Places) -> Done {
    let (input, output) = places.pair(
        args,
        "Usage: upscayl-next batch -i <inputDir|comic.cbz> -o <outputDir> [options]",
    )?;
    require_faces(app, args)?;
    let model = picture_model(app, &args.model, args.effort, &input);
    let payload = BatchUpscaylPayload {
        batch_folder_path: text(&input),
        include_subfolders: args.recursive,
        files: None,
        double_upscale: args.double,
        image: settings(args, &input, &output, &model),
    };
    let folder = with_run(app, args, places, |run| {
        images::run_batch_flat(run, &payload)
    })?;
    say(format_args!("Batch upscaled into: {}", folder.display()));
    Ok(())
}

fn blend(app: &App, args: &Args, places: &Places) -> Done {
    let (Some(a), Some(b), Some(output)) = (&args.image_a, &args.image_b, &args.output) else {
        return Err(Failure::Usage(
            "Usage: upscayl-next blend --a <imgA> --b <imgB> -o <outputDir> [--alpha 50]".into(),
        ));
    };
    let output = places.of(output);
    std::fs::create_dir_all(&output)?;
    let payload = BlendImagesPayload {
        image_a_path: text(&places.of(a)),
        image_b_path: text(&places.of(b)),
        output_dir: text(&output),
        alpha_percent: Some(f64::from(args.alpha)),
        save_image_as: args.format.clone(),
        compression: args.compression,
        ..BlendImagesPayload::default()
    };
    let rule = BlendRule::Cli {
        overwrite: args.overwrite,
    };
    let done = images::blend(app, &payload, rule)?;
    let file = Path::new(&done.result.output_path);
    if done.skipped {
        skipped(file);
    } else {
        say(format_args!("Blended image saved: {}", file.display()));
    }
    Ok(())
}

fn one_video(app: &Arc<App>, args: &Args, places: &Places) -> Done {
    let (input, output) = places.pair(
        args,
        "Usage: upscayl-next video -i <video> -o <outputDir> [options]",
    )?;
    std::fs::create_dir_all(&output)?;
    if !video::has_ffmpeg(app) {
        return Err(Failure::Run(
            "Error: FFmpeg (ffmpeg and ffprobe) is not installed.".into(),
        ));
    }
    let payload = VideoUpscaylPayload {
        video_path: text(&input),
        output_path: text(&output),
        scale: args.scale,
        model: args.model.clone(),
        gpu_id: args.gpu.clone(),
        custom_width: args.width,
        use_custom_width: args.width.is_some(),
        tile_size: args.tile,
        tta_mode: args.tta,
        threads: args.threads.clone(),
        video_codec: args.codec.clone(),
        video_container: args.container.clone().unwrap_or_else(|| "mp4".into()),
        video_quality: args.quality.clone(),
        keep_audio: args.keep_audio,
        keep_gif: args.container.is_none(),
        intermediate_format: "png".into(),
        // As in version 2, the command line encodes in software.
        use_hardware_encoding: false,
        deduplicate_frames: false,
        trim_start_seconds: args.start,
        trim_end_seconds: args.end,
        resumable: false,
        resume_session_id: None,
        effort: args.effort.unwrap_or_default(),
        frame_interpolation: args.fps_mult,
        interpolation_engine: "ffmpeg".into(),
        ..VideoUpscaylPayload::default()
    };
    let expected = video::expected_output(app, &payload)
        .map_err(|error| Failure::Usage(format!("Error: {error}")))?;
    let Some(expected) = expected else {
        return Err(Failure::Run(if input.is_file() {
            format!("Error: no video found in {}", input.display())
        } else {
            "Error: ffprobe failed or is not installed.".into()
        }));
    };
    if expected.exists() && !args.overwrite {
        skipped(&expected);
        return Ok(());
    }
    let job: Arc<JobContext> = app.jobs.start(JobKind::Interactive);
    let gif = expected.extension().is_some_and(|e| e == "gif");
    // A GIF that stays a GIF is upscaled as medium: nothing is mixed.
    if !gif {
        say_video_mixture(payload.effort, &payload.model);
    }
    let mut shown = 0;
    let mut progress = |info: &VideoProgressInfo| {
        let (stage, line) = match info.stage.as_str() {
            "extracting" => (1, "1/3 Extracting frames..."),
            "upscaling" => (2, "2/3 Upscaling frames..."),
            _ => (3, "3/3 Encoding video..."),
        };
        if !gif && stage > shown {
            shown = stage;
            say(line);
        }
    };
    let mut warning = |warning: &str| complain(format_args!("Warning: {warning}"));
    let done = video::upscale_video(app, &job, &payload, &mut progress, &mut warning);
    app.jobs.finish(&job);
    let Some(done) = done? else {
        return Err(Failure::Run("Stopped.".into()));
    };
    // The core never replaces a file; with --overwrite the new one takes its
    // place only now that it is complete.
    let mut file = PathBuf::from(done.output_path);
    if file != expected && args.overwrite {
        rename(&file, &expected)?;
        file = expected;
    }
    let kind = if gif { "GIF" } else { "Video" };
    say(format_args!("{kind} saved: {}", file.display()));
    Ok(())
}
