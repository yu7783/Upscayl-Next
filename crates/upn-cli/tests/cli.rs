//! The built command line as a script runs it. A batch file or shell script
//! stands in for Python: it copies its input. No GPU is needed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use upn_core::testing::{self, TempFolder};

struct Fixture {
    folder: TempFolder,
    python: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let folder = TempFolder::new(name);
        let python = testing::script(
            folder.path(),
            "python",
            "if exist \"%~3\\*\" goto folder\r\ncopy /y \"%~3\" \"%~5\" >nul\r\nexit /b 0\r\n\
             :folder\r\ncopy /y \"%~3\\*\" \"%~5\" >nul",
            "if [ -d \"$3\" ]; then cp \"$3\"/* \"$5\"/; else cp \"$3\" \"$5\"; fi",
        );
        Fixture { folder, python }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// A small opaque picture.
    fn picture(&self, name: &str, shade: u8) -> PathBuf {
        let file = self.path(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let rgba = [shade, 100, 50, 255].repeat(8 * 6);
        image::save_buffer(&file, &rgba, 8, 6, image::ExtendedColorType::Rgba8).unwrap();
        file
    }

    /// Relative paths in `args` are below the temporary folder.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_upscayl-next-cli"))
            .args(args)
            .current_dir(self.folder.path())
            .env("UPN_DATA_DIR", self.path("data"))
            .env("UPSCAYL_PYTHON", &self.python)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        lines(&output.stdout)
    }

    fn fails(&self, code: i32, args: &[&str]) -> String {
        let output = self.run(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        lines(&output.stderr)
    }
}

fn lines(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

fn size(file: &Path) -> (u32, u32) {
    image::image_dimensions(file).unwrap()
}

/// Files that a run left half done.
fn leftovers(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".upscayl-tmp"))
        .collect()
}

const MODEL: &str = "fake.pth";

#[test]
fn help_version_models_and_wrong_usage() {
    let f = Fixture::new("cli-usage");
    let version = env!("CARGO_PKG_VERSION");
    assert!(f
        .ok(&[])
        .starts_with(&format!("Upscayl-Next CLI v{version} (Sirius)\n")));
    assert_eq!(f.ok(&["-v"]), format!("upscayl-next v{version} (Sirius)\n"));
    let models = f.ok(&["models", "--search", "ultrasharp"]);
    assert!(
        models.starts_with("Bundled Models:\n  - ultrasharp-4x\n\n"),
        "{models}"
    );
    assert_eq!(
        f.fails(2, &["image", "--nope"]),
        "Error: Unknown option \"--nope\".\n"
    );
    assert!(f
        .fails(2, &["image"])
        .starts_with("Usage: upscayl-next image -i"));
    assert!(f
        .fails(2, &["compare", "-i", "a", "-o", "b"])
        .starts_with("Usage:"));
    assert_eq!(
        f.fails(2, &["video", "--double", "--face-restore"]),
        "Error: --face-restore and --double cannot be used with \"video\".\n"
    );
    assert_eq!(
        f.fails(2, &["blend"]),
        "Usage: upscayl-next blend --a <imgA> --b <imgB> -o <outputDir> [--alpha 50]\n"
    );
}

/// The list is written out here; it must stay the one of the page.
#[test]
fn bundled_models_are_those_of_the_page() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../common/models-list.ts");
    let source = std::fs::read_to_string(file).unwrap();
    let ids: Vec<&str> = source
        .lines()
        .filter_map(|line| line.strip_prefix("  \"")?.strip_suffix("\": {"))
        .collect();
    let printed = Fixture::new("cli-models").ok(&["models"]);
    let bundled: Vec<&str> = printed
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(|line| line.trim_start_matches("  - "))
        .collect();
    assert_eq!(bundled, ids);
}

#[test]
fn images_are_named_skipped_and_kept_apart() {
    let f = Fixture::new("cli-image");
    f.picture("a/photo.png", 10);
    f.picture("b/photo.png", 200);
    let dir = f.path("data");
    let run = |input: &str, extra: &[&str]| {
        let mut args = vec![
            "image",
            "-i",
            input,
            "-o",
            "out",
            "-m",
            MODEL,
            "--models-dir",
            "m",
        ];
        args.extend(extra);
        f.ok(&args)
    };
    let out = f.path("out");
    let result = out.join("photo_upscayl_4x_fake.pth.png");
    assert_eq!(
        run("a/photo.png", &[]),
        format!("Saved: {}\n", result.display())
    );
    assert_eq!(size(&result), (32, 24));
    assert_eq!(
        run("a/photo.png", &[]),
        format!(
            "Skipped, already exists (use --overwrite): {}\n",
            result.display()
        )
    );
    assert!(run("a/photo.png", &["--overwrite"]).starts_with("Saved: "));
    // Another picture of the same name gets a name of its own.
    assert!(run("b/photo.png", &[]).contains("photo_upscayl_4x_fake.pth (1).png"));
    // --width works, also with two passes, and a double upscale is skipped too.
    let line = run("a/photo.png", &["--double", "--width", "20"]);
    let wide = out.join("photo_upscayl_20px_x2_fake.pth.png");
    assert_eq!(line, format!("Saved: {}\n", wide.display()));
    assert_eq!(size(&wide), (20, 15));
    assert!(run("a/photo.png", &["--double", "--width", "20"]).starts_with("Skipped"));
    assert!(leftovers(&out).is_empty());
    assert!(dir.join("output-index.json").is_file());
}

#[test]
fn a_batch_mirrors_folders_and_fails_for_a_broken_file() {
    let f = Fixture::new("cli-batch");
    f.picture("in/a.png", 10);
    f.picture("in/sub/b.png", 20);
    std::fs::write(f.path("in/broken.png"), "not a picture").unwrap();
    let args = [
        "batch", "-i", "in", "-o", "out", "-m", MODEL, "-s", "2", "-r",
    ];
    let error = f.fails(1, &args);
    assert!(
        error.ends_with("No output file was created for: broken.png\n"),
        "{error}"
    );
    let out = f.path("out");
    assert_eq!(size(&out.join("a.png")), (16, 12));
    assert_eq!(size(&out.join("sub/b.png")), (16, 12));
    assert!(leftovers(&out).is_empty());
    std::fs::remove_file(f.path("in/broken.png")).unwrap();
    let again = f.ok(&args);
    assert_eq!(
        again.matches("Skipped, already exists").count(),
        2,
        "{again}"
    );
    assert!(again.ends_with(&format!("Batch upscaled into: {}\n", out.display())));
    std::fs::create_dir(f.path("empty")).unwrap();
    let empty = f.fails(1, &["batch", "-i", "empty", "-o", "out2"]);
    assert!(empty.starts_with("No PNG, JPG, WebP or CBZ files were found in: "));
}

#[test]
fn compare_runs_each_model_and_blend_mixes_two_pictures() {
    let f = Fixture::new("cli-compare");
    f.picture("a.png", 0);
    f.picture("b.png", 200);
    let printed = f.ok(&[
        "compare",
        "-i",
        "a.png",
        "-o",
        "out",
        "--models",
        "one.pth,two.pth",
        "--models-dir",
        "m",
    ]);
    assert!(
        printed.starts_with("Running model: one.pth...\n  -> "),
        "{printed}"
    );
    assert!(f.path("out/a_upscayl_4x_two.pth.png").is_file());

    let blend = [
        "blend", "--a", "a.png", "--b", "b.png", "-o", "mix", "--alpha", "25",
    ];
    let printed = f.ok(&blend);
    assert!(printed.starts_with("Blended image saved: "), "{printed}");
    let file = PathBuf::from(printed.trim_end().split_once(": ").unwrap().1);
    let mixed = image::open(&file).unwrap().to_rgb8();
    assert_eq!(mixed.get_pixel(0, 0).0, [50, 100, 50]);
    assert!(f.ok(&blend).starts_with("Skipped, already exists"));
}
