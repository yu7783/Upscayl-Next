//! The image commands, run as the page runs them. A batch file or shell script
//! stands in for the Python backend: it copies its input, so that the results
//! only differ by what upn-core does itself.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use upn_core::channels as ch;
use upn_core::fallback::Tools;
use upn_core::images::{run_gif, trash_files};
use upn_core::jobs::JobKind;
use upn_core::testing::{self, Call, RecordingHost, TempFolder};
use upn_core::types::{MultiModelTrashPayload, VideoProgressInfo, VideoUpscaylPayload};
use upn_core::App;

/// Any id with the extension of a Python model; the name says 4x.
const MODEL: &str = "fake.pth";

struct Fixture {
    folder: TempFolder,
    app: Arc<App>,
    host: Arc<RecordingHost>,
}

impl Fixture {
    fn with(name: &str, windows: &str, unix: &str) -> Fixture {
        let folder = TempFolder::new(name);
        let (app, host) = testing::app(folder.path());
        let native = folder.path().join("native");
        std::fs::create_dir_all(native.join("upscayl_native")).unwrap();
        std::fs::write(native.join("upscayl_native/__main__.py"), "").unwrap();
        app.upscalers.set_tools(Tools {
            upscayl_bin: None,
            python: Some(testing::script(folder.path(), "python", windows, unix)),
            native_dir: native,
        });
        Fixture { folder, app, host }
    }

    fn new(name: &str) -> Fixture {
        Fixture::with(
            name,
            "if exist \"%~3\\*\" goto folder\r\ncopy /y \"%~3\" \"%~5\" >nul\r\n\
             echo 50.00%% 1>&2\r\nexit /b 0\r\n:folder\r\ncopy /y \"%~3\\*\" \"%~5\" >nul\r\n\
             for %%f in (\"%~3\\*\") do echo Successful 1>&2",
            "if [ -d \"$3\" ]; then for f in \"$3\"/*; do cp \"$f\" \"$5\"/; \
             echo Successful >&2; done; else cp \"$3\" \"$5\"; echo '50.00%' >&2; fi",
        )
    }

    fn dir(&self, name: &str) -> PathBuf {
        let dir = self.folder.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Send a command and wait until it is over.
    fn run(&self, channel: &str, payload: Value) {
        self.host.clear();
        self.app.invoke(channel, payload).unwrap();
    }

    fn texts(&self, channel: &str) -> Vec<String> {
        self.host
            .events(channel)
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn errors(&self) -> Vec<String> {
        self.texts(ch::UPSCAYL_ERROR)
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn settings(extra: Value) -> Value {
    let mut all = json!({
        "model": MODEL, "gpuId": null, "saveImageAs": "png", "scale": "4",
        "compression": "0", "customWidth": null, "useCustomWidth": false,
        "tileSize": null, "ttaMode": false, "copyMetadata": false, "overwrite": false,
    });
    for (key, value) in extra.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

fn picture(file: &Path, width: u32, height: u32) {
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([if x < width / 2 { 250 } else { 0 }, y as u8, 0])
    });
    image.save(file).unwrap();
}

/// A JPEG that the camera says to turn by 90 degrees, with XMP.
fn rotated_photo(file: &Path) {
    picture(file, 40, 20);
    let jpeg = std::fs::read(file).unwrap();
    let mut with = vec![0xff, 0xd8];
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<private/>";
    for segment in [&exif[..], &xmp[..]] {
        with.extend([0xff, 0xe1]);
        with.extend((segment.len() as u16 + 2).to_be_bytes());
        with.extend(segment);
    }
    with.extend(&jpeg[2..]);
    std::fs::write(file, with).unwrap();
}

fn size(file: &Path) -> (u32, u32) {
    let reader = image::ImageReader::open(file).unwrap();
    reader
        .with_guessed_format()
        .unwrap()
        .into_dimensions()
        .unwrap()
}

fn contains(file: &Path, part: &[u8]) -> bool {
    let bytes = std::fs::read(file).unwrap();
    bytes.windows(part.len()).any(|w| w == part)
}

fn files(dir: &Path) -> Vec<String> {
    fn visit(dir: &Path, prefix: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                visit(&entry.path(), &format!("{name}/"), found);
            } else {
                found.push(name);
            }
        }
    }
    let mut found = Vec::new();
    visit(dir, "", &mut found);
    found.sort();
    found
}

#[test]
fn a_single_image_is_named_resized_reused_and_stays_upright() {
    let f = Fixture::new("images-single");
    let out = f.dir("out");
    let photo = f.folder.path().join("photo.jpg");
    rotated_photo(&photo);
    for format in ["png", "jpg", "webp"] {
        let payload = settings(json!({
            "imagePath": text(&photo), "outputPath": text(&out), "saveImageAs": format,
        }));
        f.run(ch::UPSCAYL, payload.clone());
        assert!(f.errors().is_empty(), "{:?}", f.errors());
        let result = out.join(format!("photo_upscayl_4x_{MODEL}.{format}"));
        assert_eq!(f.host.events(ch::UPSCAYL_DONE), [json!(text(&result))]);
        // Not rotated; the tag says how to show it, nothing else is copied.
        assert_eq!(size(&result), (160, 80), "{format}");
        assert!(contains(&result, b"\x12\x01\x03\0\x01\0\0\0\x06\0"));
        assert!(!contains(&result, b"<private/>"));
        assert_eq!(f.texts(ch::UPSCAYL_PROGRESS), ["50.00%\n"]);
        assert!(f.host.calls().contains(&Call::AllowFile(result.clone())));

        // The second time the result is there already: no run.
        f.run(ch::UPSCAYL, payload);
        assert_eq!(f.host.events(ch::UPSCAYL_DONE), [json!(text(&result))]);
        assert!(f.texts(ch::UPSCAYL_PROGRESS).is_empty());
    }
    let payload = settings(json!({
        "imagePath": text(&photo), "outputPath": text(&out), "copyMetadata": true,
        "overwrite": true, "useCustomWidth": true, "customWidth": "100",
    }));
    f.run(ch::UPSCAYL, payload);
    let result = out.join(format!("photo_upscayl_100px_{MODEL}.png"));
    assert_eq!(size(&result), (100, 50));
    assert!(contains(&result, b"<private/>"));
}

#[test]
fn errors_are_reported_once_and_leave_nothing_behind() {
    let f = Fixture::with(
        "images-crash",
        "echo something odd 1>&2\r\nexit /b 3",
        "echo something odd >&2; exit 3",
    );
    let out = f.dir("out");
    let image = f.folder.path().join("a.png");
    picture(&image, 8, 8);
    let payload = settings(json!({"imagePath": text(&image), "outputPath": text(&out)}));

    f.run(ch::UPSCAYL, payload.clone());
    assert_eq!(f.errors().len(), 1);
    assert!(f.errors()[0].contains("exit 3"), "{:?}", f.errors());
    f.run(ch::DOUBLE_UPSCAYL, payload);
    assert!(f.errors()[0].starts_with("Error upscaling image. Error: "));
    assert!(files(&out).is_empty());
    assert!(!f.app.jobs.has_active(JobKind::Interactive));

    let missing = settings(json!({"imagePath": "gone.png", "outputPath": text(&out)}));
    f.run(ch::UPSCAYL, missing);
    assert_eq!(
        f.errors(),
        ["The selected image path is not a valid file: gone.png"]
    );
    let nowhere = settings(json!({"imagePath": text(&image), "outputPath": ""}));
    f.run(ch::UPSCAYL, nowhere);
    assert_eq!(f.errors(), ["The output path is not a valid folder: "]);
}

#[test]
fn a_double_upscale_has_its_own_name_and_two_passes() {
    let f = Fixture::new("images-double");
    let out = f.dir("out");
    let image = f.folder.path().join("a.png");
    picture(&image, 8, 6);
    f.run(
        ch::DOUBLE_UPSCAYL,
        settings(json!({"imagePath": text(&image), "outputPath": text(&out)})),
    );
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    let result = out.join(format!("a_upscayl_4x2_{MODEL}.png"));
    assert_eq!(size(&result), (128, 96));
    assert_eq!(
        f.host.events(ch::UPSCAYL_PASS_INFO),
        [
            json!({"pass":1,"totalPasses":2}),
            json!({"pass":2,"totalPasses":2})
        ]
    );
    assert!(f
        .texts(ch::DOUBLE_UPSCAYL_PROGRESS)
        .contains(&"0.00%\n".to_string()));
    assert_eq!(
        f.host.events(ch::DOUBLE_UPSCAYL_DONE),
        [json!(text(&result))]
    );
}

#[test]
fn a_batch_keeps_folders_skips_results_and_goes_on_after_a_bad_file() {
    let f = Fixture::new("images-batch");
    let input = f.dir("tree");
    f.dir("tree/a/深い");
    f.dir("tree/upscayl_png_old_4x");
    picture(&input.join("root.png"), 8, 8);
    picture(&input.join("a/one.jpg"), 8, 8);
    picture(&input.join("a/one.png"), 8, 8);
    picture(&input.join("a/深い/two.bmp"), 8, 8);
    picture(&input.join("upscayl_png_old_4x/old.png"), 8, 8);
    std::fs::write(input.join("a/broken.png"), "not a picture").unwrap();
    let result = input.join(format!("upscayl_png_{MODEL}_4x"));
    let folder = settings(json!({"batchFolderPath": text(&input), "outputPath": text(&input)}));

    f.run(ch::FOLDER_UPSCAYL, folder.clone());
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    assert_eq!(files(&result), ["root.png"]);

    let mut deep = folder.clone();
    deep["includeSubfolders"] = json!(true);
    deep["doubleUpscale"] = json!(true);
    for _ in 0..2 {
        f.run(ch::FOLDER_UPSCAYL, deep.clone());
        assert!(f.errors().is_empty(), "{:?}", f.errors());
        assert_eq!(
            files(&result),
            ["a/one.png", "a/one.png.png", "a/深い/two.png", "root.png"]
        );
    }
    assert_eq!(size(&result.join("root.png")), (128, 128));
    assert!(!input.join(".upscayl-tmp").exists());
    let warnings = f.texts(ch::UPSCAYL_WARNING);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("broken.png"));
    let progress = f.host.events(ch::FOLDER_UPSCAYL_PROGRESS_INFO);
    let last = progress.last().unwrap();
    assert_eq!(
        (&last["total"], &last["completed"], &last["fraction"]),
        (&json!(5), &json!(5), &json!(1.0))
    );
    assert!(f
        .texts(ch::FOLDER_UPSCAYL_PROGRESS)
        .contains(&"Successful\n".to_string()));
    assert_eq!(
        f.host.events(ch::FOLDER_UPSCAYL_DONE),
        [json!(text(&result))]
    );

    let mut chosen = folder;
    chosen["files"] = json!(["root.png"]);
    chosen["includeSubfolders"] = json!(true);
    chosen["scale"] = json!("2");
    f.run(ch::FOLDER_UPSCAYL, chosen);
    let result = input.join(format!("upscayl_png_{MODEL}_2x"));
    assert_eq!(files(&result), ["root.png"]);
}

#[test]
fn a_batch_without_readable_images_says_why() {
    let f = Fixture::new("images-empty");
    let input = f.dir("in");
    let payload = settings(json!({"batchFolderPath": text(&input), "outputPath": text(&input)}));
    f.run(ch::FOLDER_UPSCAYL, payload.clone());
    assert!(f.errors()[0].starts_with("No PNG, JPG or WebP images were found in: "));
    assert!(f.errors()[0].ends_with("if the images are inside other folders."));

    std::fs::write(input.join("bad.png"), "x").unwrap();
    f.run(ch::FOLDER_UPSCAYL, payload);
    assert_eq!(f.errors().len(), 1);
    assert!(f.errors()[0].contains("Couldn't read the image"));
    assert!(f.host.events(ch::FOLDER_UPSCAYL_DONE).is_empty());
}

#[test]
fn a_comic_keeps_its_page_names_and_a_damaged_one_does_not_end_the_batch() {
    let f = Fixture::new("images-comic");
    let input = f.dir("in");
    let out = f.dir("out");
    let page = f.folder.path().join("page.jpg");
    picture(&page, 8, 8);
    let page = std::fs::read(page).unwrap();
    let comic = input.join("vol 1.cbz");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&comic).unwrap());
    for (name, data) in [
        ("ch1/001.jpg", &page[..]),
        ("__MACOSX/ch1/._001.jpg", b"x"),
        ("ComicInfo.xml", b"<ComicInfo/>"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    std::fs::write(input.join("broken.cbz"), "not a zip").unwrap();

    f.run(
        ch::FOLDER_UPSCAYL,
        settings(json!({"batchFolderPath": text(&input), "outputPath": text(&out)})),
    );
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    assert!(f.texts(ch::UPSCAYL_WARNING)[0].contains("broken.cbz"));
    let result = out.join(format!("upscayl_png_{MODEL}_4x"));
    assert_eq!(files(&result), ["vol 1.cbz"]);
    let file = std::fs::File::open(result.join("vol 1.cbz")).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut names: Vec<String> = archive.file_names().map(String::from).collect();
    names.sort();
    assert_eq!(names, ["ComicInfo.xml", "ch1/001.png"]);
    let mut page = Vec::new();
    std::io::copy(&mut archive.by_name("ch1/001.png").unwrap(), &mut page).unwrap();
    let page = image::load_from_memory(&page).unwrap();
    assert_eq!((page.width(), page.height()), (32, 32));
    assert!(!out.join(".upscayl-tmp").exists());
}

#[test]
fn a_batch_never_writes_into_its_source_folder() {
    let f = Fixture::new("images-source");
    let out = f.dir("out");
    let input = f.dir(&format!("out/upscayl_png_{MODEL}_4x"));
    picture(&input.join("a.png"), 8, 8);
    f.run(
        ch::FOLDER_UPSCAYL,
        settings(json!({"batchFolderPath": text(&input), "outputPath": text(&out)})),
    );
    assert!(f.errors()[0].starts_with("The output folder must not be a source folder: "));
    assert_eq!(size(&input.join("a.png")), (8, 8));
}

#[test]
fn a_comparison_goes_on_after_a_failing_model() {
    let f = Fixture::new("images-compare");
    let out = f.dir("out");
    let image = f.folder.path().join("a.png");
    picture(&image, 8, 8);
    let payload = settings(json!({
        "imagePath": text(&image), "outputPath": text(&out),
        "models": ["bad:model", "one.pth", "one.pth", "two.pth"],
    }));
    f.run(ch::MULTI_MODEL_UPSCAYL, payload.clone());
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    let done = &f.host.events(ch::MULTI_MODEL_UPSCAYL_DONE)[0];
    let states: Vec<_> = done["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["error", "done", "done"]);
    assert_eq!(f.host.events(ch::MULTI_MODEL_UPSCAYL_RESULT).len(), 3);
    assert!(out.join("a_upscayl_4x_two.pth.png").is_file());

    f.run(ch::MULTI_MODEL_UPSCAYL, payload);
    let done = &f.host.events(ch::MULTI_MODEL_UPSCAYL_DONE)[0];
    assert_eq!(done["results"][1]["cached"], json!(true));

    f.run(
        ch::MULTI_MODEL_UPSCAYL,
        settings(json!({"imagePath": text(&image), "outputPath": text(&out), "models": []})),
    );
    assert_eq!(f.errors(), ["Please select at least one model to compare."]);
}

#[test]
fn a_region_is_cut_from_the_upright_picture_and_old_previews_go() {
    let f = Fixture::new("images-roi");
    let photo = f.folder.path().join("photo.jpg");
    rotated_photo(&photo);
    // The photo is 40 x 20 as stored and 20 x 40 as shown.
    let payload = settings(json!({
        "imagePath": text(&photo), "outputPath": "",
        "roi": {"x": 0, "y": 0, "width": 100, "height": 30}, "models": [MODEL],
    }));
    let run = || {
        f.run(ch::ROI_UPSCAYL, payload.clone());
        assert!(f.errors().is_empty(), "{:?}", f.errors());
        f.host.events(ch::ROI_UPSCAYL_DONE)[0].clone()
    };
    let first = run();
    assert_eq!(
        first["roi"],
        json!({"x":0.0,"y":0.0,"width":20.0,"height":30.0})
    );
    let crop = PathBuf::from(first["cropInputPath"].as_str().unwrap());
    assert_eq!(size(&crop), (20, 30));
    let result = PathBuf::from(first["results"][0]["outputPath"].as_str().unwrap());
    assert_eq!(size(&result), (80, 120));
    run();
    assert!(!crop.parent().unwrap().exists());

    let mut small = payload.clone();
    small["roi"] = json!({"x": 0, "y": 0, "width": 4, "height": 4});
    f.run(ch::ROI_UPSCAYL, small);
    assert!(f.errors()[0].starts_with("Selected ROI region is too small"));
}

#[test]
fn blending_mixes_names_and_keeps_pairs_apart() {
    let f = Fixture::new("images-blend");
    let out = f.dir("out");
    let solid = |name: &str, side: u32, value: u8| {
        let file = f.folder.path().join(name);
        image::RgbImage::from_pixel(side, side, image::Rgb([value, 0, 0]))
            .save(&file)
            .unwrap();
        file
    };
    let (a, b, c) = (
        solid("a.png", 4, 200),
        solid("b.png", 8, 100),
        solid("c.png", 8, 0),
    );
    let blend = |a: &Path| {
        f.app.invoke(
            ch::BLEND_IMAGES,
            json!({
                "imageAPath": text(a), "imageBPath": text(&b), "outputDir": text(&out),
                "baseName": "写真", "labelA": "一", "labelB": "二", "alphaPercent": 25,
                "saveImageAs": "png", "compression": 50,
            }),
        )
    };
    let result = blend(&a).unwrap();
    let file = out.join("写真_blend_一_75_二_25.png");
    assert_eq!(result["outputPath"], json!(text(&file)));
    assert_eq!(
        (&result["width"], &result["alphaPercent"]),
        (&json!(8), &json!(25))
    );
    let pixels = image::open(&file).unwrap().into_rgb8();
    assert_eq!(pixels.get_pixel(3, 3).0, [175, 0, 0]);
    assert_eq!(blend(&a).unwrap()["outputPath"], result["outputPath"]);
    let other = blend(&c).unwrap();
    assert!(other["outputPath"]
        .as_str()
        .unwrap()
        .ends_with("25 (1).png"));
    let missing = blend(Path::new("gone.png")).unwrap_err();
    assert!(missing.starts_with("Image A not found: "), "{missing}");
}

#[test]
fn face_restoration_without_its_script_only_warns() {
    let f = Fixture::new("images-face");
    let out = f.dir("out");
    let image = f.folder.path().join("a.png");
    picture(&image, 8, 8);
    let status = f.app.invoke(ch::CHECK_FACE_RESTORE, Value::Null).unwrap();
    assert_eq!(status["available"], json!(false));
    f.run(
        ch::UPSCAYL,
        settings(json!({
            "imagePath": text(&image), "outputPath": text(&out), "faceRestore": true,
        })),
    );
    assert!(f.texts(ch::UPSCAYL_WARNING)[0].starts_with("face_restore.py not found"));
    assert_eq!(f.host.events(ch::UPSCAYL_DONE).len(), 1);
}

#[test]
fn protected_sources_are_never_discarded() {
    let folder = TempFolder::new("images-protected");
    let source = folder.path().join("a.png");
    std::fs::write(&source, "x").unwrap();
    let result = trash_files(&MultiModelTrashPayload {
        file_paths: vec![text(&source)],
        protected_paths: vec![text(&source)],
    });
    assert!(result.trashed.is_empty() && result.failed.len() == 1);
    assert!(source.exists());
}

/// "a GIF stays an animated GIF" of version 2, with the FFmpeg on PATH.
#[test]
fn a_gif_stays_an_animated_gif() {
    let (Some(ffmpeg), Some(ffprobe)) = (
        upn_core::process::find_executable("ffmpeg"),
        upn_core::process::find_executable("ffprobe"),
    ) else {
        eprintln!("skipped: no FFmpeg on PATH");
        return;
    };
    let f = Fixture::new("images-gif");
    let work = f.dir("gif");
    let mut list = String::from("ffconcat version 1.0\n");
    for (i, (color, seconds)) in [([255, 0, 0], 0.7), ([0, 0, 255], 2.0), ([0, 255, 0], 5.0)]
        .iter()
        .enumerate()
    {
        let frame = image::RgbImage::from_pixel(16, 16, image::Rgb(*color));
        frame.save(work.join(format!("{i}.png"))).unwrap();
        list += &format!("file '{i}.png'\noption framerate 100\nduration {seconds}\n");
    }
    std::fs::write(work.join("list.txt"), list).unwrap();
    let input = work.join("in.gif");
    let mut make = upn_core::process::command(&ffmpeg);
    make.args(["-v", "error", "-f", "concat", "-safe", "0", "-i"])
        .arg(work.join("list.txt"))
        .args([
            "-fps_mode",
            "passthrough",
            "-loop",
            "0",
            "-final_delay",
            "500",
        ])
        .arg(&input);
    let made = upn_core::process::run(make, std::time::Duration::from_secs(30), None).unwrap();
    assert!(made.status.success(), "{}", made.stderr_text());

    let payload: VideoUpscaylPayload = serde_json::from_value(json!({
        "videoPath": text(&input), "outputPath": text(&work), "model": MODEL, "scale": "2",
    }))
    .unwrap();
    let job = f.app.jobs.start(JobKind::Interactive);
    let mut stages = Vec::new();
    let mut report = |p: &VideoProgressInfo| stages.push(p.stage.clone());
    let done = run_gif(&f.app, &job, &payload, &mut report, &mut |_| {})
        .unwrap()
        .unwrap();
    assert_eq!((done.container.as_str(), done.total_frames), ("gif", 3));
    assert_eq!(stages.last().map(String::as_str), Some("encoding"));
    let output = PathBuf::from(&done.output_path);
    // Width and height of the screen.
    assert_eq!(std::fs::read(&output).unwrap()[6..10], [32, 0, 32, 0]);
    let mut ask = upn_core::process::command(&ffprobe);
    ask.args([
        "-v",
        "error",
        "-show_entries",
        "packet=duration_time",
        "-of",
        "csv=p=0",
    ])
    .arg(&output);
    let answer = upn_core::process::run(ask, std::time::Duration::from_secs(30), None).unwrap();
    let delays: Vec<f64> = answer
        .stdout_text()
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').parse().ok())
        .collect();
    assert_eq!(delays, [0.7, 2.0, 5.0]);
    assert!(contains(&output, b"NETSCAPE2.0\x03\x01\0\0"));

    f.app.jobs.stop(JobKind::Interactive);
    assert!(run_gif(&f.app, &job, &payload, &mut |_| {}, &mut |_| {})
        .unwrap()
        .is_none());
    assert_eq!(
        files(&work).iter().filter(|n| n.ends_with(".gif")).count(),
        2
    );
}

/// The engine itself, on a GPU if there is one: a batch of small pictures with
/// transparency, the stages overlapping.
#[test]
fn a_batch_on_the_engine_writes_every_picture() {
    let folder = TempFolder::new("images-engine");
    let (app, host) = testing::app(folder.path());
    let input = folder.path().join("in");
    std::fs::create_dir(&input).unwrap();
    for i in 0..6 {
        let image = image::RgbaImage::from_fn(24, 16, |x, y| {
            image::Rgba([
                x as u8 * 9,
                y as u8 * 9,
                i * 40,
                if x < 8 { 0 } else { 255 },
            ])
        });
        image.save(input.join(format!("{i}.png"))).unwrap();
    }
    let payload = settings(json!({
        "batchFolderPath": text(&input), "outputPath": text(folder.path()),
        "model": "orca-sr-core-x2", "scale": "2", "saveImageAs": "webp",
    }));
    app.invoke(ch::FOLDER_UPSCAYL, payload).unwrap();
    let errors = host.events(ch::UPSCAYL_ERROR);
    if errors.iter().any(|e| e.to_string().contains("Invalid GPU")) {
        eprintln!("skipped: no Vulkan device");
        return;
    }
    assert!(errors.is_empty(), "{errors:?}");
    let result = folder.path().join("upscayl_webp_orca-sr-core-x2_2x");
    assert_eq!(files(&result).len(), 6);
    let first = image::open(result.join("0.webp")).unwrap().into_rgba8();
    assert_eq!(first.dimensions(), (48, 32));
    assert_eq!(first.get_pixel(0, 0).0[3], 0);
    assert_eq!(first.get_pixel(47, 0).0[3], 255);
}

/// A stand-in that reports and then hangs, for the model called `slow.pth`
/// (`%~9`), until it is stopped.
fn slow_fixture(name: &str) -> Fixture {
    Fixture::with(
        name,
        "if \"%~9\"==\"slow.pth\" goto slow\r\ncopy /y \"%~3\" \"%~5\" >nul\r\nexit /b 0\r\n\
         :slow\r\necho 10.00%% 1>&2\r\n\"%SystemRoot%\\System32\\ping.exe\" -n 8 127.0.0.1 >nul",
        "if [ \"$9\" = slow.pth ]; then echo '10.00%' >&2; exec sleep 8; fi; cp \"$3\" \"$5\"",
    )
}

/// Send, stop once `progress` arrived, and wait until the command has let go.
fn stop_midway(f: &Fixture, channel: &str, payload: Value, progress: &str) {
    f.host.clear();
    f.app.send(channel, payload);
    f.host.wait_for(progress);
    f.app.send(ch::STOP, Value::Null);
    f.app.quit();
}

#[test]
fn stop_during_a_batch_leaves_nothing_behind() {
    let f = slow_fixture("images-stop-batch");
    let input = f.dir("in");
    let out = f.dir("out");
    picture(&input.join("a.png"), 8, 8);
    picture(&input.join("b.png"), 8, 8);
    let payload = settings(json!({
        "batchFolderPath": text(&input), "outputPath": text(&out), "model": "slow.pth",
    }));
    stop_midway(
        &f,
        ch::FOLDER_UPSCAYL,
        payload,
        ch::FOLDER_UPSCAYL_PROGRESS_INFO,
    );
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    assert!(f.host.events(ch::FOLDER_UPSCAYL_DONE).is_empty());
    assert!(files(&out).is_empty(), "{:?}", files(&out));
    assert!(!out.join(".upscayl-tmp").exists());
}

#[test]
fn stop_during_a_comparison_keeps_what_was_finished() {
    let f = slow_fixture("images-stop-compare");
    let out = f.dir("out");
    let image = f.folder.path().join("a.png");
    picture(&image, 8, 8);
    let payload = settings(json!({
        "imagePath": text(&image), "outputPath": text(&out),
        "models": [MODEL, "slow.pth"],
    }));
    stop_midway(
        &f,
        ch::MULTI_MODEL_UPSCAYL,
        payload,
        ch::MULTI_MODEL_UPSCAYL_RESULT,
    );
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    let done = f.host.events(ch::MULTI_MODEL_UPSCAYL_DONE);
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0]["stopped"], true);
    assert_eq!(done[0]["results"].as_array().unwrap().len(), 1);
    assert_eq!(files(&out), [format!("a_upscayl_4x_{MODEL}.png")]);
}

#[test]
fn a_batch_that_cannot_start_leaves_no_temporary_folder() {
    let f = Fixture::new("images-batch-no-model");
    let input = f.dir("in");
    let out = f.dir("out");
    picture(&input.join("a.png"), 8, 8);
    let payload = settings(json!({
        "batchFolderPath": text(&input), "outputPath": text(&out), "model": "bad:name",
    }));
    f.run(ch::FOLDER_UPSCAYL, payload);
    assert_eq!(f.errors().len(), 1);
    assert!(!out.join(".upscayl-tmp").exists());
}

/// A crash can leave the temporary file of a comic behind.
#[test]
fn a_half_written_comic_is_not_an_input() {
    let f = Fixture::new("images-comic-leftover");
    let input = f.dir("in");
    let out = f.dir("out");
    std::fs::write(input.join(".upscayl-tmp-1a2b.cbz"), "half").unwrap();
    picture(&input.join("a.png"), 8, 8);
    let payload = settings(json!({"batchFolderPath": text(&input), "outputPath": text(&out)}));
    f.run(ch::FOLDER_UPSCAYL, payload);
    assert!(f.errors().is_empty(), "{:?}", f.errors());
    assert!(f.texts(ch::UPSCAYL_WARNING).is_empty());
}

/// upscayl-bin for real, for what upn-engine cannot run.
/// `cargo test -- --ignored`; needs a GPU.
#[test]
#[ignore]
fn upscayl_bin_runs_through_the_fallback() {
    use upn_core::fallback::{self, External};
    use upn_core::models::{ModelSpec, Runtime};
    let folder = TempFolder::new("images-binary");
    let paths = testing::paths(folder.path());
    let tools = Tools {
        upscayl_bin: Some(paths.bin_dir().join("upscayl-bin.exe")),
        ..Tools::default()
    };
    let input = folder.path().join("入力 photo.png");
    picture(&input, 32, 24);
    let output = folder.path().join("out.png");
    let request = External {
        input,
        output: output.clone(),
        model: ModelSpec {
            id: "upscayl-lite-4x".into(),
            dir: paths.resources.join("models"),
            runtime: Runtime::Ncnn,
        },
        format: upn_core::types::ImageFormat::Png,
        size: upn_core::upscale::Size::Scale(2),
        compression: 0,
        tile: 0,
        tta: false,
        gpu: String::new(),
        threads: None,
    };
    let job = upn_core::jobs::Jobs::default().start(JobKind::Interactive);
    let mut seen = Vec::new();
    fallback::run(&tools, &job, &request, &mut |event| {
        seen.push(format!("{event:?}"))
    })
    .unwrap();
    println!("{seen:?}");
    assert_eq!(size(&output), (64, 48));
}

/// A real move to the recycle bin. `cargo test -- --ignored`.
#[test]
#[ignore]
fn a_discarded_file_goes_to_the_recycle_bin() {
    let folder = TempFolder::new("images-recycle");
    let file = folder.path().join("upn-recycle-test.png");
    picture(&file, 4, 4);
    let result = trash_files(&MultiModelTrashPayload {
        file_paths: vec![text(&file)],
        protected_paths: Vec::new(),
    });
    assert!(result.failed.is_empty(), "{:?}", result.failed[0].error);
    assert!(!file.exists());
}

/// "Auto" above medium judges every picture of a folder on its own.
#[test]
fn a_folder_mixes_each_picture_by_what_it_shows() {
    use upn_core::effort::Effort;
    use upn_core::mix;
    use upn_core::upscale::{Options, Size};

    let folder = TempFolder::new("images-mix");
    let (app, host) = testing::app(folder.path());
    let input = folder.path().join("in");
    std::fs::create_dir(&input).unwrap();
    let colours = [[230, 60, 60], [60, 200, 90], [50, 80, 220], [240, 220, 70]];
    image::RgbImage::from_fn(96, 96, |x, y| {
        image::Rgb(colours[(x / 48 + 2 * (y / 48)) as usize])
    })
    .save(input.join("drawing.png"))
    .unwrap();
    let mut seed = 1u32;
    image::RgbImage::from_fn(96, 96, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let v = (seed >> 16) as u8;
        image::Rgb([v, v / 2 + 60, v / 3 + 40])
    })
    .save(input.join("photo.png"))
    .unwrap();

    let payload = settings(json!({
        "batchFolderPath": text(&input), "outputPath": text(folder.path()),
        "model": "orca-sr-auto-x2", "effort": "high",
    }));
    app.invoke(ch::FOLDER_UPSCAYL, payload).unwrap();
    let errors = host.events(ch::UPSCAYL_ERROR);
    if errors.iter().any(|e| e.to_string().contains("Invalid GPU")) {
        eprintln!("skipped: no Vulkan device");
        return;
    }
    assert!(errors.is_empty(), "{errors:?}");

    let job = app.jobs.start(JobKind::Interactive);
    let options = Options {
        size: Size::Scale(4),
        ..Options::default()
    };
    let mut recipes = Vec::new();
    for name in ["drawing.png", "photo.png"] {
        let source = image::open(input.join(name)).unwrap().into_rgba8();
        let source = upn_core::Pixels::new(96, 96, source.into_raw()).unwrap();
        let recipe = mix::recipe(Effort::High, "orca-sr-auto-x2", &source);
        let expected = mix::picture(&app, &job, &source, &recipe, None, &options, &mut |_| {});
        let result = folder
            .path()
            .join("upscayl_png_orca-sr-auto-x2-high_4x")
            .join(name);
        let result = image::open(result).unwrap().into_rgba8();
        let worst = result
            .as_raw()
            .iter()
            .zip(&expected.unwrap().rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "{name}: {worst}");
        recipes.push(recipe);
    }
    assert_ne!(recipes[0], recipes[1]);
}
