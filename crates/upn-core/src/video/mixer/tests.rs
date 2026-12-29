use super::*;
use crate::effort::{video_plan, Effort};
use crate::jobs::JobKind;
use crate::testing::{self, TempFolder};
use crate::upscale::Size;

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn frames_and_their_parts_are_mirrored_left_to_right() {
    // 3x2 pixels, each with its number in all channels.
    let frame: Vec<u8> = (0..6u8).flat_map(|n| [n; 4]).collect();
    let mut mirrored = Vec::new();
    mirror_frame(&frame, 3, &mut mirrored);
    let numbers: Vec<u8> = mirrored.chunks(4).map(|p| p[0]).collect();
    assert_eq!(numbers, [2, 1, 0, 5, 4, 3]);

    let mut parts = Vec::new();
    mirror_parts(&[rect(0, 0, 16, 16), rect(32, 8, 5, 4)], 40, &mut parts);
    assert_eq!(parts, [rect(24, 0, 16, 16), rect(3, 8, 5, 4)]);
}

#[test]
fn models_and_their_turns_are_averaged_and_rounded_once() {
    // Two pixels; the mirrored results come the other way round.
    let core = [10, 10, 10, 255, 100, 100, 100, 255];
    let core_mirrored = [103, 103, 103, 255, 11, 11, 11, 255];
    let anime = [50, 50, 50, 255, 200, 200, 200, 255];
    let mut into = [0; 8];
    blend(
        (&core, None),
        Some(((&anime, None), WHOLE / 4)),
        2,
        &mut into,
    );
    assert_eq!(into, [20, 20, 20, 255, 125, 125, 125, 255]);
    blend((&core, Some(&core_mirrored)), None, 2, &mut into);
    assert_eq!(into, [11, 11, 11, 255, 102, 102, 102, 255]);
    // The anime model has the same turns as the core.
    let anime_mirrored = [201, 201, 201, 255, 53, 53, 53, 255];
    blend(
        (&core, Some(&core_mirrored)),
        Some(((&anime, Some(&anime_mirrored)), WHOLE / 4)),
        2,
        &mut into,
    );
    let mean = |a: f32, b: f32, c: f32, d: f32| {
        ((a + b) / 2.0 * 0.75 + (c + d) / 2.0 * 0.25).round() as u8
    };
    assert_eq!(into[0], mean(10.0, 11.0, 50.0, 53.0));
    assert_eq!(into[4], mean(100.0, 103.0, 200.0, 201.0));
}

fn picture(width: u32, height: u32, seed: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let v = (x * (7 + seed) + y * 11 + (x * y) % 13 * seed) as u8;
            [v, v.wrapping_add(40), 255 - v, 255]
        })
        .collect()
}

#[test]
fn a_model_that_sat_out_a_frame_computes_all_of_the_next() {
    let folder = TempFolder::new("mixer");
    let (app, _host) = testing::app(folder.path());
    app.upscalers.set_tuning(false);
    let model = models::locate("orca-sr-core-x2", None, &app.paths).unwrap();
    let job = app.jobs.start(JobKind::Queue);
    let options = Options {
        size: Size::Native,
        ..Default::default()
    };
    let load = || {
        let plan = video_plan(Effort::XHigh, crate::family::AUTO_ID);
        let mut warn = |text: &str| panic!("{text}");
        Mixed::load(&app, &job, &model, &options, (40, 24), plan, &mut warn).unwrap()
    };
    let (first, second) = (picture(40, 24, 0), picture(40, 24, 5));
    let mut out = vec![0; 80 * 48 * 4];
    let mut whole = out.clone();
    load().process(&second, None, true, &mut whole).unwrap();

    let mut mixed = load();
    mixed.process(&first, None, true, &mut out).unwrap();
    // The anime model does not see the second picture here...
    mixed.process(&second, None, false, &mut out).unwrap();
    assert_ne!(out, whole);
    // ...so "nothing changed" must not give it its result of the first.
    mixed.process(&second, Some(&[]), true, &mut out).unwrap();
    assert!(out == whole);
}

#[test]
fn scenes_that_are_not_drawn_are_the_core_result_restored_by_hand() {
    let folder = TempFolder::new("mixer-restore");
    let (app, _host) = testing::app(folder.path());
    app.upscalers.set_tuning(false);
    let model = models::locate("orca-sr-core-x2", None, &app.paths).unwrap();
    let job = app.jobs.start(JobKind::Queue);
    let options = Options {
        size: Size::Native,
        ..Default::default()
    };
    let load = |effort| {
        let plan = video_plan(effort, crate::family::AUTO_ID);
        let mut warn = |text: &str| panic!("{text}");
        Mixed::load(&app, &job, &model, &options, (40, 24), plan, &mut warn).unwrap()
    };
    let (first, second) = (picture(40, 24, 0), picture(40, 24, 5));
    let mut core = vec![0; 80 * 48 * 4];
    let mut out = core.clone();
    let mut high = load(Effort::High);
    let mut medium = load(Effort::Medium);
    // The second frame with nothing marked as changed: the raw result of the
    // first is kept, and restored from the whole second frame.
    for (input, changed) in [(&first, None), (&second, Some(&[][..]))] {
        medium.process(input, changed, false, &mut core).unwrap();
        high.process(input, changed, false, &mut out).unwrap();
        let mut wanted = core.clone();
        Restore::frames()
            .apply(&job, &mut wanted, (80, 48), input, (40, 24))
            .unwrap();
        assert!(wanted != core, "the test needs something to restore");
        assert!(out == wanted);
    }

    // A drawn scene is the mixture alone.
    let mut drawn = vec![0; out.len()];
    high.process(&first, None, true, &mut drawn).unwrap();
    let mut mixture = load(Effort::High);
    mixture.restore = None;
    mixture.process(&first, None, true, &mut out).unwrap();
    assert!(drawn == out);
}
