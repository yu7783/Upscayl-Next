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

#[test]
fn the_time_of_auto_is_that_of_all_its_models() {
    let folder = TempFolder::new("estimate-effort");
    let (app, _host) = testing::app(folder.path());
    let data = app.paths.data.clone();
    let time = |model: &str, scale: &str| {
        let value = json!({"kind": "image", "width": 1000, "height": 1000,
            "model": model, "scale": scale});
        estimate_with(&app, &request(value), GPU)
    };
    assert_eq!(time("orca-auto-high-anime", "2"), None);
    for (model, seconds) in [("digital-art-4x", 20), ("orca-sr-core-x2", 1)] {
        let spent = Duration::from_secs(seconds);
        note(&data, &key(GPU, model, false), 1_000_000, spent);
    }
    let seconds = |model: &str, scale: &str| {
        let found = time(model, scale).unwrap();
        assert!(found.measured);
        let pixels = f64::from(scale.parse::<u32>().unwrap().pow(2));
        found.seconds - pixels * SAVE_SECONDS - 0.02
    };
    assert!((seconds("orca-auto-medium-anime", "4") - 20.0).abs() < 1e-6);
    assert!((seconds("orca-auto-high-anime", "2") - 21.0).abs() < 1e-6);
    // For 4x the 2x model runs again on its own result.
    assert!((seconds("orca-auto-high-anime", "4") - 25.0).abs() < 1e-6);
    // The third model was never measured, and nothing else is known.
    assert_eq!(time("orca-auto-xhigh-anime", "4"), None);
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
