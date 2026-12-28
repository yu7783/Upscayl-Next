//! Compares every bundled model with upscayl-bin (ncnn), and all convolution
//! shaders with each other. Needs a Vulkan driver; lavapipe is enough.

use std::path::{Path, PathBuf};
use std::process::Command;

use upn_engine::gpu::{self, Gpu};
use upn_engine::graph::Graph;
use upn_engine::runner::{conv_shaders, Model, Tuning};
use upn_engine::upscale::Upscaler;
use upn_engine::{ncnn, synthetic};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn open_gpu() -> Gpu {
    let gpus = gpu::list().expect("a Vulkan driver, for example mesa-vulkan-drivers");
    Gpu::open(gpu::default_gpu(&gpus).expect("a GPU")).unwrap()
}

/// Gradients, edges and some texture; odd sizes on purpose.
fn picture(width: u32, height: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(width, height, |x, y| {
        let wave = |a: f32, b: f32| ((x as f32 * a + y as f32 * b).sin() * 50.0 + 128.0) as u8;
        let edge = if (x / 9 + y / 7) % 2 == 0 { 40 } else { 0 };
        let noise = ((x * 7919 + y * 104_729) % 23) as u8;
        image::Rgba([
            wave(0.21, 0.13) + edge,
            wave(0.05, 0.33) + noise,
            wave(0.4, 0.02),
            255,
        ])
    })
}

fn upscale(
    gpu: &Gpu,
    graph: Graph,
    tuning: Tuning,
    image: &image::RgbaImage,
    tile: u32,
) -> Vec<u8> {
    run(
        Upscaler::new(gpu, Model::new(gpu, graph, tuning).unwrap()),
        image,
        tile,
    )
}

fn run(mut upscaler: Upscaler, image: &image::RgbaImage, tile: u32) -> Vec<u8> {
    upscaler
        .run(image, image.width(), image.height(), tile, &mut |_| true)
        .unwrap()
}

/// (largest difference, mean difference) of the colors.
fn difference(a: &[u8], b: &[u8]) -> (u8, f64) {
    assert_eq!(a.len(), b.len());
    let mut largest = 0;
    let mut sum = 0u64;
    for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let d = a[c].abs_diff(b[c]);
            largest = largest.max(d);
            sum += u64::from(d);
        }
    }
    (largest, sum as f64 / (a.len() / 4 * 3) as f64)
}

const WIDTH: u32 = 45;
const HEIGHT: u32 = 31;

fn compare_with_ncnn(folder: &str, name: &str) {
    let binary = root().join("resources/linux/bin/upscayl-bin");
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("upn-reference-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (source, expected) = (dir.join("in.png"), dir.join("out.png"));
    let picture = picture(WIDTH, HEIGHT);
    picture.save(&source).unwrap();
    let output = Command::new(binary)
        .args(["-f", "png", "-g", "0", "-t", "400", "-n", name])
        .arg("-m")
        .arg(root().join(folder))
        .arg("-i")
        .arg(&source)
        .arg("-o")
        .arg(&expected)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr).into_owned();
    let expected = image::open(&expected).unwrap_or_else(|_| panic!("upscayl-bin failed: {log}"));
    std::fs::remove_dir_all(&dir).unwrap();

    let expected = expected.to_rgba8();

    let layers = ncnn::load(&root().join(folder), name).unwrap();
    let render = |fp16: bool| {
        let mut gpu = open_gpu();
        gpu.info.fp16 &= fp16;
        let graph = Graph::new(&layers).unwrap();
        assert_eq!(
            expected.dimensions(),
            (WIDTH * graph.scale, HEIGHT * graph.scale)
        );
        let mut upscaler = Upscaler::new(&gpu, Model::new(&gpu, graph, Tuning::default()).unwrap());
        // The padding of upscayl-bin.
        upscaler.padding = 10;
        run(upscaler, &picture, 0)
    };
    // ncnn calculates with 16-bit floats as well. Deep models amplify the
    // rounding, so both are measured against the result with 32-bit floats.
    let exact = render(false);
    let (ncnn_largest, ncnn_mean) = difference(&expected, &exact);
    let (largest, mean) = difference(&render(true), &exact);
    println!("{name}: {largest}, {mean:.3} (ncnn: {ncnn_largest}, {ncnn_mean:.3})");
    assert!(
        ncnn_mean < 1.5,
        "{name} differs from ncnn: {ncnn_largest}, {ncnn_mean}"
    );
    assert!(
        mean < ncnn_mean * 2.0 + 0.1,
        "{name} is imprecise: {largest}, {mean}"
    );
}

macro_rules! models {
    ($($test:ident: $folder:literal, $name:literal;)+) => {
        $(#[test] fn $test() { compare_with_ncnn($folder, $name) })+
    };
}

models! {
    digital_art: "resources/models", "digital-art-4x";
    high_fidelity: "resources/models", "high-fidelity-4x";
    remacri: "resources/models", "remacri-4x";
    ultramix: "resources/models", "ultramix-balanced-4x";
    ultrasharp: "resources/models", "ultrasharp-4x";
    lite: "resources/models", "upscayl-lite-4x";
    standard: "resources/models", "upscayl-standard-4x";
    anime_x2: "models", "realesr-animevideov3-x2";
    anime_x3: "models", "realesr-animevideov3-x3";
    anime_x4: "models", "realesr-animevideov3-x4";
    video_x2: "models", "orca-sr-core-x2";
}

fn check_shader(name: &str) {
    let gpu = open_gpu();
    let picture = picture(29, 23);
    let graph = || Graph::new(&synthetic::rrdb_x2(1)).unwrap();
    let expected = upscale(&gpu, graph(), Tuning::default(), &picture, 0);
    let conv = conv_shaders()
        .iter()
        .position(|shader| shader.0 == name)
        .unwrap();
    // A tiny budget also covers convolutions that are split into bands.
    let tuning = Tuning {
        conv,
        group: [4, 2],
        macs_per_submit: 5e5,
    };
    let (largest, _) = difference(&upscale(&gpu, graph(), tuning, &picture, 0), &expected);
    assert!(largest <= 1, "{name}: {largest}");
}

macro_rules! shaders {
    ($($test:ident: $name:literal;)+) => {
        #[test] fn all_shaders_are_tested() {
            assert_eq!(conv_shaders().len(), [$($name),+].len());
        }
        $(#[test] fn $test() { check_shader($name) })+
    };
}

shaders! {
    shader_4x2: "4x2";
    shader_2x2: "2x2";
    shader_4x1: "4x1";
    shader_4x4: "4x4";
    shader_4x2_packed: "4x2_packed";
    shader_2x2_packed: "2x2_packed";
    shader_4x1_packed: "4x1_packed";
    shader_4x4_packed: "4x4_packed";
}

#[test]
fn tiles_have_no_seams() {
    let gpu = open_gpu();
    let picture = picture(150, 90);
    // Depends on fewer pixels than the padding of a tile has.
    let graph = || Graph::new(&synthetic::compact(32, 8, 2)).unwrap();
    assert_eq!(graph().receptive_radius(), 10);
    let whole = upscale(&gpu, graph(), Tuning::default(), &picture, 160);
    let tiled = upscale(&gpu, graph(), Tuning::default(), &picture, 32);
    assert!(difference(&whole, &tiled).0 <= 1);
}

#[test]
fn shaders_are_up_to_date() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let status = Command::new("sha256sum")
        .args(["--check", "--quiet", "spv/SOURCES"])
        .current_dir(folder)
        .status();
    // Not available on Windows.
    if let Ok(status) = status {
        assert!(status.success(), "run crates/upn-engine/shaders/compile.sh");
    }
}

/// Takes about a minute without a real GPU: cargo test -- --ignored
#[test]
#[ignore]
fn full_size_pictures_work() {
    let gpu = open_gpu();
    let picture = picture(1280, 720);
    let graph = || Graph::new(&synthetic::compact(32, 8, 2)).unwrap();
    let whole = upscale(&gpu, graph(), Tuning::default(), &picture, 1280);
    let tiled = upscale(&gpu, graph(), Tuning::default(), &picture, 512);
    assert!(difference(&whole, &tiled).0 <= 1);

    let model = Model::new(
        &gpu,
        Graph::new(&synthetic::rrdb_x2(1)).unwrap(),
        Tuning::default(),
    )
    .unwrap();
    let (all, largest) = model.memory(1312, 752).unwrap();
    println!(
        "memory of an RRDBNet: {} MB, {} MB",
        all >> 20,
        largest >> 20
    );
    let result = run(Upscaler::new(&gpu, model), &picture, 1280);
    assert_eq!(result.len(), 2560 * 1440 * 4);
}
