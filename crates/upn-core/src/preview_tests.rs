use serde_json::json;

use super::*;
use crate::testing::{self, TempFolder};

#[test]
fn parts_are_limited_around_their_middle_and_get_context_on_the_grid() {
    let part = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    let whole = part(0, 0, 4000, 3000);
    assert_eq!(limit(whole, 4000, 3000, 640), part(1680, 1180, 640, 640));
    // Never outside of the picture.
    assert_eq!(
        limit(part(90, 5, 50, 500), 100, 80, 640),
        part(90, 5, 10, 75)
    );
    assert_eq!(limit(part(200, 0, 0, 0), 100, 80, 640), part(99, 0, 1, 1));
    assert_eq!(
        with_context(part(100, 10, 50, 50), 1000, 70),
        part(64, 0, 128, 70)
    );
}

#[test]
fn a_cropped_part_keeps_its_pixels() {
    let rgba = (0..6 * 4 * 4).map(|i| i as u8).collect();
    let image = Pixels::new(6, 4, rgba).unwrap();
    let part = Rect {
        x: 2,
        y: 1,
        width: 3,
        height: 2,
    };
    let cut = crop(&image, part).unwrap();
    assert_eq!((cut.width, cut.height), (3, 2));
    assert_eq!(cut.rgba[..4], image.rgba[32..36]);
    assert_eq!(cut.rgba[12..16], image.rgba[56..60]);
}

#[test]
fn auto_takes_the_light_model_with_low_effort_only() {
    let folder = TempFolder::new("preview-effort");
    let (app, _host) = testing::app(folder.path());
    let picture = folder.path().join("in.png");
    let mut seed = 1u32;
    image::RgbaImage::from_fn(96, 96, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let v = (seed >> 16) as u8;
        image::Rgba([v, v / 2 + 60, v / 3 + 40, 255])
    })
    .save(&picture)
    .unwrap();
    let source = source(&Previews::default(), &picture).unwrap();
    let taken = |id: &str, effort| {
        let recipe = recipe(&app, id, effort, &source).unwrap();
        recipe.parts[0].model.clone()
    };
    assert_eq!(taken(family::AUTO_ID, Effort::Low), "upscayl-lite-4x");
    assert_ne!(taken(family::AUTO_ID, Effort::Medium), "upscayl-lite-4x");
    assert_eq!(taken("digital-art-4x", Effort::Low), "digital-art-4x");
}

#[test]
fn an_older_request_answers_nothing_and_slow_models_are_refused() {
    let folder = TempFolder::new("preview");
    let (app, _host) = testing::app(folder.path());
    let picture = folder.path().join("in.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([1, 2, 3, 255]))
        .save(&picture)
        .unwrap();
    let ask = |token: u64, model: &str| {
        let request = json!({"token": token, "imagePath": picture, "model": model,
            "scale": "2", "rect": {"x": 0, "y": 0, "width": 40, "height": 30}});
        app.invoke(channels::PREVIEW_REGION, request)
    };
    assert_eq!(ask(5, "net.pth"), Err(TOO_SLOW.to_string()));
    assert_eq!(ask(4, "net.pth"), Ok(Value::Null));
    assert_eq!(ask(5, "net.pth"), Ok(Value::Null));
    // Closing only stops.
    let closed = app.invoke(channels::PREVIEW_REGION, json!({"token": 6}));
    assert_eq!(closed, Ok(Value::Null));
    assert!(!app.jobs.has_active(JobKind::Preview));
}

/// The part must look like the same place of the whole result. Needs a GPU;
/// without one there is nothing to compare.
#[test]
fn a_part_equals_the_same_place_of_the_whole_result() {
    if crate::gpu::gpus()
        .iter()
        .all(|g| g.kind == upn_engine::gpu::GpuKind::Software)
    {
        return;
    }
    let folder = TempFolder::new("preview-equal");
    let (app, _host) = testing::app(folder.path());
    let picture = folder.path().join("in.png");
    let mut seed = 1u32;
    image::RgbaImage::from_fn(200, 150, |x, y| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let v = ((x / 7 + y / 5) % 2 * 120) as u8 + (seed >> 26) as u8;
        image::Rgba([v, v / 2 + 40, 200 - v / 2, 255])
    })
    .save(&picture)
    .unwrap();
    for (token, model, tta, effort) in [
        (1, "realesr-animevideov3-x2", false, Effort::Medium),
        (2, "orca-sr-core-x2", true, Effort::Medium),
        // A mixture with its restoration.
        (3, family::AUTO_ID, false, Effort::High),
    ] {
        let (pixels, _) = read(&picture).unwrap();
        let job = app.jobs.start(JobKind::Interactive);
        let options = Options {
            size: Size::Scale(2),
            tta,
            ..Options::default()
        };
        let recipe = mix::recipe(effort, model, &pixels);
        let whole =
            mix::picture(&app, &job, &pixels, &recipe, None, &options, &mut |_| {}).unwrap();
        app.jobs.finish(&job);
        let request = json!({"token": token, "imagePath": picture, "effort": effort,
            "model": model, "scale": "2", "ttaMode": tta,
            "rect": {"x": 60, "y": 40, "width": 70, "height": 50}});
        let answer = app.invoke(channels::PREVIEW_REGION, request).unwrap();
        let part = image::open(answer["path"].as_str().unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(part.dimensions(), (140, 100));
        let worst = part
            .enumerate_pixels()
            .flat_map(|(x, y, p)| {
                let at = (((y + 80) * whole.width + x + 120) * 4) as usize;
                let other = &whole.rgba[at..at + 4];
                p.0.iter().zip(other).map(|(a, b)| a.abs_diff(*b))
            })
            .max()
            .unwrap();
        println!("{model} tta={tta}: largest difference {worst}");
        // The large 4x models see further than the context of a part: they
        // alone differ by up to 3.
        let allowed = if effort.mixes() { 3 } else { 2 };
        assert!(worst <= allowed, "{model} tta={tta}: {worst}");
    }
}
