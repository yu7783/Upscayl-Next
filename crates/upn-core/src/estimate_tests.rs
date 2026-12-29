use serde_json::json;

use super::*;
use crate::testing::{self, TempFolder};

const GPU: &str = "Test GPU|1.0";

fn request(value: Value) -> Request {
    serde_json::from_value(value).unwrap()
}

#[test]
fn measured_times_win_over_the_tuning_and_nothing_known_is_null() {
    let folder = TempFolder::new("estimate");
    let (app, _host) = testing::app(folder.path());
    let data = app.paths.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    let video = request(json!({"kind": "video", "width": 1000, "height": 1000,
        "count": 100, "model": "orca-sr-auto-x2", "scale": "2"}));
    assert_eq!(estimate_with(&app, &video, GPU), None);

    let tuning = json!({GPU: {"macsPerSubmit": 1e11}});
    std::fs::write(data.join(TUNING_FILE), tuning.to_string()).unwrap();
    let rough = estimate_with(&app, &video, GPU).unwrap();
    assert!(!rough.measured && rough.seconds > 0.0);

    // 2 seconds per megapixel, noted for the general model of the family.
    let core = key(GPU, family::CORE_ID, false);
    note(&data, &core, 1_000_000, Duration::from_secs(2));
    let known = estimate_with(&app, &video, GPU).unwrap();
    assert!(known.measured);
    assert!((known.seconds - 2.0 * 100.0 * VIDEO_OVERHEAD).abs() < 1e-6);

    // The time of a video job counts for videos as it is.
    note(&data, &video_key(&core), 1_000_000, Duration::from_secs(3));
    let of_videos = estimate_with(&app, &video, GPU).unwrap();
    assert!((of_videos.seconds - 300.0).abs() < 1e-6);

    // A later measurement moves it part of the way; tiny ones are ignored.
    note(&data, &core, 1_000_000, Duration::from_secs(4));
    note(&data, &core, 1000, Duration::from_secs(9));
    let speed = load(&data, FILE)[&core].as_f64().unwrap();
    assert!((speed - 2.8).abs() < 1e-9, "{speed}");

    // Twice the input, and a second pass on the doubled result.
    let still = |double: bool| {
        let value = json!({"kind": "image", "width": 1000, "height": 500, "count": 1,
            "model": family::CORE_ID, "scale": "2", "double": double});
        estimate_with(&app, &request(value), GPU).unwrap().seconds
    };
    assert!(still(true) > 4.0 * still(false));
}

/// Note this many seconds per megapixel for a model.
fn took(data: &Path, model: &str, tta: bool, seconds: u64) {
    note(
        data,
        &key(GPU, model, tta),
        1_000_000,
        Duration::from_secs(seconds),
    );
}

/// One megapixel to one of the same size with "Auto".
fn auto(kind: &str, effort: &str, shares: Option<[f32; 3]>) -> Request {
    request(
        json!({"kind": kind, "width": 1000, "height": 1000, "count": 1,
        "model": family::AUTO_ID, "scale": 1, "effort": effort, "shares": shares}),
    )
}

const SAVED: f64 = SAVE_SECONDS + 0.02;

#[test]
fn a_picture_mixture_is_the_sum_of_its_parts_and_saved_once() {
    let folder = TempFolder::new("estimate-mixture");
    let (app, _host) = testing::app(folder.path());
    let data = app.paths.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    let drawn = Shares {
        real: 0.0,
        anime: 1.0,
        text: 0.0,
    };
    let recipe = effort::picture_recipe(Effort::XHigh, family::AUTO_ID, &drawn);
    let of = |effort: &str, shares| estimate_with(&app, &auto("image", effort, shares), GPU);
    let shares = Some([0.0, 1.0, 0.0]);
    // Drawings at xhigh: one model turned eight times, one as it is.
    let turned: Vec<bool> = recipe.parts.iter().map(|part| part.tta).collect();
    assert_eq!(turned, [true, false]);

    // A part whose speed nothing says makes the whole unknown.
    for part in &recipe.parts[1..] {
        took(&data, &part.model, part.tta, 2);
    }
    assert_eq!(of("xhigh", shares), None);
    took(&data, &recipe.parts[0].model, recipe.parts[0].tta, 2);
    let sum: f64 = recipe.parts.iter().map(|_| 2.0).sum();
    let known = of("xhigh", shares).unwrap();
    assert!(known.measured);
    assert!((known.seconds - sum - SAVED).abs() < 1e-9, "{known:?}");

    // Without shares it is a photo, whose first model is the standard one.
    let photo = effort::picture_recipe(
        Effort::XHigh,
        family::AUTO_ID,
        &Shares {
            real: 1.0,
            anime: 0.0,
            text: 0.0,
        },
    );
    for part in &photo.parts {
        took(&data, &part.model, part.tta, 2);
    }
    let sum: f64 = photo.parts.iter().map(|_| 2.0).sum();
    let unknown = of("xhigh", None).unwrap();
    assert!((unknown.seconds - sum - SAVED).abs() < 1e-9, "{unknown:?}");
    // For photos nothing is better than high.
    assert_eq!(photo.parts.len(), 1);
    assert_eq!(of("high", None), Some(unknown));

    // Medium is what it was: the general model stands for "Auto".
    took(&data, family::CORE_ID, false, 7);
    for effort in ["medium", ""] {
        let medium = of(effort, shares).unwrap();
        assert!((medium.seconds - 7.0 - SAVED).abs() < 1e-9, "{medium:?}");
    }
}

#[test]
fn tta_is_the_recorded_time_or_eight_times_the_plain_one() {
    let folder = TempFolder::new("estimate-tta");
    let (app, _host) = testing::app(folder.path());
    let data = app.paths.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    let mut wanted = auto("image", "low", None);
    wanted.tta = true;
    let lite = effort::picture_recipe(
        Effort::Low,
        family::AUTO_ID,
        &Shares {
            real: 1.0,
            anime: 0.0,
            text: 0.0,
        },
    )
    .parts[0]
        .model
        .clone();
    took(&data, &lite, false, 2);
    let turned = estimate_with(&app, &wanted, GPU).unwrap();
    assert!(!turned.measured);
    assert!((turned.seconds - 16.0 - SAVED).abs() < 1e-9, "{turned:?}");
    took(&data, &lite, true, 11);
    let recorded = estimate_with(&app, &wanted, GPU).unwrap();
    assert!(recorded.measured);
    assert!(
        (recorded.seconds - 11.0 - SAVED).abs() < 1e-9,
        "{recorded:?}"
    );
}

#[test]
fn videos_mix_the_anime_model_into_drawn_content_and_read_once() {
    let folder = TempFolder::new("estimate-video");
    let (app, _host) = testing::app(folder.path());
    let data = app.paths.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    // 3 seconds for a whole job with the general model, reading and writing too.
    let core = video_key(&key(GPU, family::CORE_ID, false));
    note(&data, &core, 1_000_000, Duration::from_secs(3));
    let core_alone = 3.0 / VIDEO_OVERHEAD;
    let film = Some([1.0, 0.0, 0.0]);
    let drawn = Some([0.0, 1.0, 0.0]);
    let of = |effort: &str, shares| estimate_with(&app, &auto("video", effort, shares), GPU);
    let near = |found: Option<Estimate>, wanted: f64| {
        let found = found.unwrap();
        assert!((found.seconds - wanted).abs() < 1e-9, "{found:?} {wanted}");
    };
    // The anime model is not needed for films.
    for effort in ["low", "medium", "high"] {
        near(of(effort, film), 3.0);
    }
    near(of("high", None), 3.0);
    near(of("medium", drawn), 3.0);
    near(of("xhigh", film), 3.0 + core_alone);
    assert_eq!(of("high", drawn), None);

    took(&data, effort::ANIME_VIDEO_ID, false, 1);
    near(of("high", drawn), 3.0 + 1.0);
    near(of("xhigh", drawn), 3.0 + core_alone + 2.0 * 1.0);
    assert!(of("xhigh", drawn).unwrap().measured);
}

#[test]
fn a_folder_is_counted_by_the_headers_of_its_pictures() {
    let folder = TempFolder::new("estimate-folder");
    std::fs::create_dir(folder.path().join("sub")).unwrap();
    for (name, width) in [("a.png", 20), ("b.jpg", 30), ("sub/c.png", 40)] {
        image::RgbImage::new(width, 10)
            .save(folder.path().join(name))
            .unwrap();
    }
    std::fs::write(folder.path().join("note.txt"), "x").unwrap();
    assert_eq!(folder_pixels(folder.path(), None, false), (2, 500));
    assert_eq!(folder_pixels(folder.path(), None, true), (3, 900));
    let only = ["b.jpg".to_string()];
    assert_eq!(folder_pixels(folder.path(), Some(&only), true), (1, 300));
}
