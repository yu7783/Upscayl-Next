//! Pictures and frames through the real engine with the small bundled model, and
//! the change to upscayl-bin for what the engine cannot run. Small images only.

use std::sync::Arc;

use upn_core::fallback::Tools;
use upn_core::jobs::{JobContext, JobKind};
use upn_core::models::{locate, ModelSpec, Runtime};
use upn_core::testing::{self, RecordingHost, TempFolder};
use upn_core::upscale::{Options, Progress, Size};
use upn_core::{App, Error, Pixels};

/// The tests share one GPU.
static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Setup {
    app: Arc<App>,
    _host: Arc<RecordingHost>,
    model: ModelSpec,
    job: Arc<JobContext>,
    folder: TempFolder,
    _gpu: std::sync::MutexGuard<'static, ()>,
}

fn setup(name: &str) -> Setup {
    let gpu = GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = TempFolder::new(name);
    let (app, host) = testing::app(folder.path());
    let model = locate("orca-sr-core-x2", None, &app.paths).unwrap();
    let job = app.jobs.start(JobKind::Interactive);
    Setup {
        app,
        _host: host,
        model,
        job,
        folder,
        _gpu: gpu,
    }
}

fn picture(width: u32, height: u32, alpha: u8) -> Pixels {
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| [(x * 5) as u8, (y * 7) as u8, ((x + y) * 3) as u8, alpha]);
    Pixels::new(width, height, data.collect()).unwrap()
}

/// Mean difference of the colours.
fn distance(a: &Pixels, b: &Pixels) -> f64 {
    let sum: u64 = a
        .rgba
        .chunks(4)
        .zip(b.rgba.chunks(4))
        .flat_map(|(a, b)| (0..3).map(move |c| u64::from(a[c].abs_diff(b[c]))))
        .sum();
    sum as f64 / (a.rgba.len() / 4 * 3) as f64
}

#[test]
fn pictures_have_the_requested_size_and_keep_transparency() {
    let setup = setup("picture");
    let image = picture(40, 24, 255);
    let run = |image: &Pixels, options: Options| {
        let mut seen = Vec::new();
        let result =
            setup
                .app
                .upscalers
                .picture(&setup.job, image, &setup.model, &options, &mut |p| {
                    seen.push(p)
                });
        (result.unwrap(), seen)
    };
    let (native, seen) = run(&image, Options::default());
    assert_eq!((native.width, native.height), (80, 48));
    assert!(matches!(seen.last(), Some(Progress::Fraction(p)) if *p == 1.0));
    // It is the picture, only larger.
    assert!(distance(&native, &image.resize(80, 48).unwrap()) < 12.0);

    let (scaled, seen) = run(
        &image,
        Options {
            size: Size::Scale(4),
            ..Options::default()
        },
    );
    assert_eq!((scaled.width, scaled.height), (160, 96));
    assert!(seen.contains(&Progress::Resizing));

    let tta = Options {
        size: Size::Width(100),
        tta: true,
        ..Options::default()
    };
    let (wide, seen) = run(&image, tta);
    assert_eq!((wide.width, wide.height), (100, 60));
    assert!(distance(&wide, &image.resize(100, 60).unwrap()) < 12.0);
    let fractions: Vec<f32> = seen
        .iter()
        .filter_map(|p| match p {
            Progress::Fraction(f) => Some(*f),
            _ => None,
        })
        .collect();
    assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{fractions:?}");

    let clear = picture(40, 24, 100);
    let keep = Options {
        keep_alpha: true,
        ..Options::default()
    };
    let (result, _) = run(&clear, keep);
    assert!(result.rgba.chunks(4).all(|p| p[3].abs_diff(100) <= 1));
    let (result, _) = run(&clear, Options::default());
    assert!(result.rgba.chunks(4).all(|p| p[3] == 255));
}

/// "Auto" with all its models for a small drawing, and with the model that has
/// to run twice.
#[test]
fn auto_runs_every_model_of_its_plan() {
    let setup = setup("auto");
    let image = picture(24, 16, 100);
    let fits = |result: &Pixels, image: &Pixels| {
        distance(&result.resize(image.width, image.height).unwrap(), image)
    };
    for (id, scale) in [
        ("orca-auto-xhigh-anime", 2),
        ("orca-auto-low-photo", 4),
        ("orca-auto-low-photo", 3),
    ] {
        let plan = locate(id, None, &setup.app.paths).unwrap();
        assert_eq!((plan.id.as_str(), plan.runtime), (id, Runtime::Ncnn));
        let options = Options {
            size: Size::Scale(scale),
            keep_alpha: true,
            ..Options::default()
        };
        let mut fractions = Vec::new();
        let result = setup
            .app
            .upscalers
            .picture(&setup.job, &image, &plan, &options, &mut |p| {
                if let Progress::Fraction(f) = p {
                    fractions.push(f);
                }
            })
            .unwrap();
        assert_eq!((result.width, result.height), (24 * scale, 16 * scale));
        assert!(result.rgba.chunks(4).all(|p| p[3].abs_diff(100) <= 1));
        assert!(fits(&result, &image) < 6.0, "{id}");
        assert!(fractions.windows(2).all(|w| w[0] <= w[1] + 1e-5));
        let last = fractions.last().unwrap();
        assert!((last - 1.0).abs() < 1e-4, "{id} {last}");
    }
    // Every model was timed for the estimate of later jobs, unless the picture
    // is too small to say anything, as here.
    assert!(!setup.app.paths.data.join("speeds.json").exists());
}

#[test]
fn frames_are_the_same_as_pictures_and_a_stopped_job_gets_none() {
    let setup = setup("frames");
    let image = picture(32, 20, 255);
    let options = Options::default();
    let upscalers = &setup.app.upscalers;
    let expected = upscalers
        .picture(&setup.job, &image, &setup.model, &options, &mut |_| {})
        .unwrap();
    let mut frames = upscalers
        .frames(&setup.job, &setup.model, &options, 32, 20)
        .unwrap();
    assert_eq!((frames.scale(), frames.output_size()), (2, (64, 40)));
    let mut output = vec![0; expected.rgba.len()];
    for _ in 0..3 {
        output.fill(0);
        frames.process(&image.rgba, &mut output).unwrap();
        assert!(output == expected.rgba);
    }
    assert!(frames.process(&image.rgba[4..], &mut output).is_err());
    frames.process(&image.rgba, &mut output).unwrap();
    setup.app.jobs.stop(JobKind::Interactive);
    assert_eq!(
        frames.process(&image.rgba, &mut output),
        Err(Error::Stopped)
    );
    let after = upscalers.picture(&setup.job, &image, &setup.model, &options, &mut |_| {});
    assert_eq!(after, Err(Error::Stopped));
}

#[test]
fn what_the_engine_cannot_run_goes_to_upscayl_bin() {
    let setup = setup("unsupported");
    // A convolution of size 1x1, which the engine does not have.
    let models = setup.folder.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(
        models.join("odd.param"),
        "7767517\n2 2\nInput data 0 1 data\n\
         Convolution c 1 1 data out 0=3 1=1 6=9\n",
    )
    .unwrap();
    std::fs::write(models.join("odd.bin"), [0u8; 64]).unwrap();
    let model = locate("odd", Some(&models), &setup.app.paths).unwrap();
    assert_eq!(model.runtime, Runtime::Ncnn);
    let scale = model.graph_scale();
    assert!(matches!(scale, Err(Error::Unsupported(_))), "{scale:?}");

    // The stand-in writes the input as the result.
    let fake = testing::script(
        setup.folder.path(),
        "upscayl-bin",
        "copy /y \"%~2\" \"%~4\" >nul",
        "cp \"$2\" \"$4\"",
    );
    setup.app.upscalers.set_tools(Tools {
        upscayl_bin: Some(fake),
        ..Tools::default()
    });
    let image = picture(16, 8, 255);
    let options = Options {
        size: Size::Scale(2),
        ..Options::default()
    };
    let result = setup
        .app
        .upscalers
        .picture(&setup.job, &image, &model, &options, &mut |_| {})
        .unwrap();
    assert_eq!((result.width, result.height), (32, 16));
    // Nothing is left in the temporary folder.
    let left = std::fs::read_dir(&setup.app.paths.temp).unwrap().count();
    assert_eq!(left, 0);
}
