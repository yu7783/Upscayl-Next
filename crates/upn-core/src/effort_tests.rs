use super::*;
use crate::jobs::{JobKind, Jobs};
use crate::models::BUNDLED;

fn picture(width: u32, height: u32, colour: impl Fn(u32, u32) -> [u8; 3]) -> Pixels {
    let rgba = (0..width * height)
        .flat_map(|i| {
            let [r, g, b] = colour(i % width, i / width);
            [r, g, b, 255]
        })
        .collect();
    Pixels::new(width, height, rgba).unwrap()
}

fn plans() -> impl Iterator<Item = Plan> {
    Effort::ALL
        .into_iter()
        .flat_map(|effort| [Kind::Photo, Kind::Anime, Kind::Text].map(|kind| Plan { effort, kind }))
}

#[test]
fn ids_name_their_plan_and_nothing_else_does() {
    for plan in plans() {
        assert_eq!(Plan::parse(&plan.id()), Some(plan));
    }
    for id in [
        "orca-sr-auto-x2",
        "orca-auto-high",
        "orca-auto-max-photo",
        "orca-auto-low-cat",
        "",
    ] {
        assert_eq!(Plan::parse(id), None, "{id}");
    }
}

#[test]
fn plans_use_bundled_models_that_may_be_used_commercially() {
    for plan in plans() {
        let models = plan.models();
        for (i, id) in models.iter().enumerate() {
            assert!(BUNDLED.contains(id), "{id}");
            assert!(!["remacri-4x", "ultramix-balanced-4x", "ultrasharp-4x"].contains(id));
            assert!(!models[..i].contains(id), "{} runs {id} twice", plan.id());
        }
        if plan.effort != Effort::Low {
            assert_eq!(models[0], plan.kind.model());
        }
    }
    let count = |effort| {
        Plan {
            effort,
            kind: Kind::Photo,
        }
        .models()
        .len()
    };
    assert_eq!(Effort::ALL.map(count), [1, 1, 2, 3]);
}

#[test]
fn small_results_are_made_at_twice_the_size() {
    assert_eq!(working_scale(Size::Scale(2), 100), 2);
    assert_eq!(working_scale(Size::Scale(3), 100), 4);
    assert_eq!(working_scale(Size::Width(200), 100), 2);
    assert_eq!(working_scale(Size::Width(201), 100), 4);
    assert_eq!(working_scale(Size::Native, 100), 4);
    assert_eq!([runs(2, 4), runs(2, 2), runs(4, 2)], [2, 1, 1]);
    assert_eq!([reads(2, 4), reads(2, 2), reads(4, 4)], [5, 1, 1]);
}

#[test]
fn an_average_counts_every_picture_the_same() {
    let flat = |v: u8| picture(2, 2, move |_, _| [v; 3]);
    let mut average = flat(10);
    add(&mut average, &flat(20), 1);
    assert_eq!(average, flat(15));
    add(&mut average, &flat(45), 2);
    assert_eq!(average, flat(25));
}

#[test]
fn the_correction_brings_back_colours_and_nothing_else() {
    let jobs = Jobs::default();
    let job = jobs.start(JobKind::Interactive);
    let input = picture(24, 17, |x, y| [100 + x as u8, 90 + y as u8, 60]);
    for (scale, blocks) in [(2, false), (4, false), (2, true), (4, true)] {
        let fitting = picture(24 * scale, 17 * scale, |x, y| {
            [100 + (x / scale) as u8, 90 + (y / scale) as u8, 60]
        });
        let mut same = fitting.clone();
        correct(&mut same, &input, blocks, &job).unwrap();
        assert_eq!(same, fitting, "a result that fits is not changed");

        // 20 too dark: half of it comes back, or all of it as a wide shift.
        let mut dark = fitting.clone();
        dark.rgba.chunks_exact_mut(4).for_each(|p| p[2] -= 20);
        correct(&mut dark, &input, blocks, &job).unwrap();
        let expected = if blocks { 60 } else { 50 };
        assert!(dark
            .rgba
            .chunks_exact(4)
            .all(|p| p[2] == expected && p[3] == 255));
    }
    // Single pixels off by less than the noise stay out of the way.
    let grey = picture(33, 33, |_, _| [128; 3]);
    let mut noisy = grey.clone();
    noisy.rgba[(16 * 33 + 16) * 4] += 9;
    let clean = picture(66, 66, |_, _| [128; 3]);
    let mut result = clean.clone();
    correct(&mut result, &noisy, true, &job).unwrap();
    assert_eq!(result, clean);
    let mut wrong = picture(65, 66, |_, _| [0; 3]);
    assert!(correct(&mut wrong, &grey, false, &job).is_err());
}

#[test]
fn blocks_of_jpeg_files_are_seen() {
    let soft = |x: u32, y: u32| {
        let v = 128.0 + 60.0 * (x as f32 / 9.0).sin() + 50.0 * (y as f32 / 7.0).cos();
        [v as u8; 3]
    };
    let image = picture(160, 128, soft);
    assert!(!shows_blocks(&image));
    let mut bytes = Vec::new();
    let rgb: Vec<u8> = image
        .rgba
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 25)
        .encode(&rgb, 160, 128, image::ExtendedColorType::Rgb8)
        .unwrap();
    let back = image::load_from_memory(&bytes).unwrap().into_rgba8();
    assert!(shows_blocks(
        &Pixels::new(160, 128, back.into_raw()).unwrap()
    ));
    assert!(!shows_blocks(&picture(8, 8, soft)));
}
