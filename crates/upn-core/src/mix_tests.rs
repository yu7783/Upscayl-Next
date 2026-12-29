use super::*;
use crate::fallback::Tools;
use crate::jobs::{JobKind, Jobs};
use crate::testing::{self, TempFolder};
use crate::upscale::Size;

fn picture_of(width: u32, height: u32, colour: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| colour(x, y));
    Pixels::new(width, height, data.collect()).unwrap()
}

/// Each pixel `factor` times in both directions, its colour moved by `shift`.
fn blocks(image: &Pixels, factor: u32, shift: [i16; 3]) -> Pixels {
    picture_of(image.width * factor, image.height * factor, |x, y| {
        let at = ((y / factor * image.width + x / factor) * 4) as usize;
        let mut pixel = [0, 0, 0, 77];
        for c in 0..3 {
            pixel[c] = (i16::from(image.rgba[at + c]) + shift[c]) as u8;
        }
        pixel
    })
}

fn restored(result: &Pixels, input: &Pixels) -> Pixels {
    let job = Jobs::default().start(JobKind::Interactive);
    let mut result = result.clone();
    restore(&job, &mut result, input).unwrap();
    result
}

#[test]
fn a_colour_shift_is_halved_and_a_perfect_result_stays() {
    // Smooth colours and hard edges.
    let input = picture_of(24, 18, |x, y| {
        let edge = if (x / 5 + y / 4) % 2 == 0 { 40 } else { 180 };
        [edge + x as u8, edge, 30 + y as u8 * 3, 255]
    });
    let perfect = blocks(&input, 4, [0; 3]);
    assert_eq!(restored(&perfect, &input), perfect);
    // Alpha (77) stays too.
    // Half of the shift is left; a half rounds up.
    let halved = blocks(&input, 4, [6, -4, 3]);
    assert_eq!(restored(&blocks(&input, 4, [12, -9, 5]), &input), halved);
}

/// Without the blur a change of single input pixels comes back where it was,
/// with the blur of pictures it is spread and weak.
#[test]
fn only_pictures_blur_the_difference() {
    let dot = |v: u8| {
        picture_of(9, 9, move |x, y| {
            let v = if (x, y) == (4, 4) { v } else { 100 };
            [v, v, v, 255]
        })
    };
    let (input, result) = (dot(180), dot(100));
    let job = Jobs::default().start(JobKind::Interactive);
    let at = |mut restore: Restore| {
        let mut out = result.rgba.clone();
        // Twice: the buffers of the first call serve the second.
        for _ in 0..2 {
            out.copy_from_slice(&result.rgba);
            restore
                .apply(&job, &mut out, (9, 9), &input.rgba, (9, 9))
                .unwrap();
        }
        out[(4 * 9 + 4) * 4]
    };
    assert_eq!(at(Restore::frames()), 140);
    let blurred = at(Restore::pictures());
    assert!((101..115).contains(&blurred), "{blurred}");
}

#[test]
fn sizes_that_do_not_divide_and_single_pixels_are_restored() {
    let flat = |width, height, v: u8| picture_of(width, height, move |_, _| [v, v + 9, 200, 255]);
    for (from, to) in [
        ((7, 5), (17, 13)),
        ((1, 1), (4, 4)),
        ((1, 1), (1, 1)),
        ((3, 1), (10, 3)),
        // Smaller than the input, as with a custom width.
        ((13, 11), (5, 4)),
    ] {
        let input = flat(from.0, from.1, 100);
        let result = restored(&flat(to.0, to.1, 130), &input);
        assert_eq!(result, flat(to.0, to.1, 115), "{from:?} to {to:?}");
    }
    // A shift in one corner is corrected there and not on the far side.
    let input = picture_of(32, 32, |_, _| [100, 100, 100, 255]);
    let off = picture_of(64, 64, |x, y| {
        let v = if x < 16 && y < 16 { 140 } else { 100 };
        [v, v, v, 255]
    });
    let result = restored(&off, &input);
    assert!(result.rgba[0].abs_diff(120) <= 1, "{}", result.rgba[0]);
    assert_eq!(result.rgba[result.rgba.len() - 4], 100);
}

#[test]
fn a_narrower_result_gets_no_moire_and_half_a_colour_shift_less() {
    // Stripes that are too fine for the result.
    let input = picture_of(96, 96, |x, _| {
        let v = if x % 4 < 2 { 60 } else { 180 };
        [v, v, v, 255]
    });
    let plain = blocks(&input, 4, [0; 3]).resize(40, 40).unwrap();
    let shifted = blocks(&input, 4, [12, -9, 5]).resize(40, 40).unwrap();
    let halved = blocks(&input, 4, [6, -4, 3]).resize(40, 40).unwrap();
    for (result, wanted) in [(&plain, &plain), (&shifted, &halved)] {
        let restored = restored(result, &input);
        let far = restored.rgba.iter().zip(&wanted.rgba);
        let far = far.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(far <= 3, "{far}");
    }
}

#[test]
fn the_parts_are_weighted_and_rounded() {
    let first = [255, 10, 0, 1, 255, 3, 2, 2];
    let second = [255, 11, 3, 3, 255, 4, 2, 4];
    let mut last = [255, 12, 255, 90, 0, 5, 1, 91];
    let mut sums = zeros(2, 1).unwrap();
    add(&mut sums, &first, 86);
    add(&mut sums, &second, 85);
    finish(&sums, &mut last, 85);
    // (10*86 + 11*85 + 12*85) / 256 = 10.99; white does not overflow.
    assert_eq!(last, [255, 11, 86, 90, 170, 4, 2, 91]);
}

/// A recipe of models that a script stands in for: it copies the picture and
/// notes that it ran.
fn fake(folder: &Path) -> (std::sync::Arc<App>, Recipe) {
    let (app, _host) = testing::app(folder);
    let native = folder.join("native");
    std::fs::create_dir_all(native.join("upscayl_native")).unwrap();
    std::fs::write(native.join("upscayl_native/__main__.py"), "").unwrap();
    app.upscalers.set_tools(Tools {
        upscayl_bin: None,
        python: Some(testing::script(
            folder,
            "python",
            "echo x>>\"%~dp0runs.txt\"\r\necho 50.00%% 1>&2\r\ncopy /y \"%~3\" \"%~5\" >nul",
            "echo x >>\"$(dirname \"$0\")/runs.txt\"; echo '50.00%' >&2; cp \"$3\" \"$5\"",
        )),
        native_dir: native,
    });
    let part = |model: &str, weight| Part {
        model: model.to_string(),
        weight,
        tta: false,
    };
    let recipe = Recipe {
        parts: vec![part("a.pth", 86), part("b.pth", 85), part("c.pth", 85)],
        restore: true,
    };
    (app, recipe)
}

#[test]
fn progress_only_goes_on_and_alpha_is_kept() {
    let folder = TempFolder::new("mix");
    let (app, recipe) = fake(folder.path());
    let job = app.jobs.start(JobKind::Interactive);
    let image = picture_of(12, 8, |x, y| [x as u8 * 20, y as u8 * 30, 90, x as u8 * 20]);
    let options = Options {
        keep_alpha: true,
        size: Size::Native,
        ..Options::default()
    };
    let mut seen = Vec::new();
    let result = picture(&app, &job, &image, &recipe, None, &options, &mut |p| {
        seen.push(p)
    })
    .unwrap();
    let alpha = |p: &Pixels| {
        p.rgba
            .iter()
            .skip(3)
            .step_by(4)
            .copied()
            .collect::<Vec<_>>()
    };
    assert_eq!(alpha(&result), alpha(&image));
    assert_eq!(seen.pop(), Some(Progress::Resizing), "{seen:?}");
    let fractions: Vec<f32> = seen
        .iter()
        .map(|p| match p {
            Progress::Fraction(f) => *f,
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(fractions.windows(2).all(|w| w[0] < w[1]), "{fractions:?}");
    assert_eq!(fractions.len(), 6, "{fractions:?}");
    assert_eq!(fractions.last(), Some(&1.0));
}

#[test]
fn stop_between_parts_runs_no_further_model() {
    let folder = TempFolder::new("mix-stop");
    let (app, recipe) = fake(folder.path());
    let job = app.jobs.start(JobKind::Interactive);
    let image = picture_of(8, 8, |_, _| [1, 2, 3, 255]);
    let error = picture(
        &app,
        &job,
        &image,
        &recipe,
        None,
        &Options::default(),
        &mut |p| {
            // The end of the first of three parts.
            if matches!(p, Progress::Fraction(f) if f > 0.3) {
                app.jobs.stop(JobKind::Interactive);
            }
        },
    )
    .unwrap_err();
    assert!(matches!(error, Error::Stopped), "{error}");
    let runs = std::fs::read_to_string(folder.path().join("runs.txt")).unwrap();
    assert_eq!(runs.lines().count(), 1);
}

#[test]
fn only_auto_above_medium_judges_the_picture() {
    let drawing = picture_of(96, 96, |x, y| {
        let colours = [[230, 60, 60], [60, 200, 90], [50, 80, 220], [240, 220, 70]];
        let [r, g, b] = colours[((x / 48) + 2 * (y / 48)) as usize];
        [r, g, b, 255]
    });
    assert_eq!(
        recipe(Effort::Medium, AUTO_ID, &drawing),
        Recipe::single(AUTO_ID)
    );
    assert_eq!(
        recipe(Effort::High, "remacri-4x", &drawing),
        Recipe::single("remacri-4x")
    );
    let high = recipe(Effort::High, AUTO_ID, &drawing);
    assert_eq!(high.parts[0].model, "digital-art-4x");
    assert!(plain(&high).is_none());
}
