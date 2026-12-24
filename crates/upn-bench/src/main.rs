//! Measures how fast a PC upscales with the new engine and with the engine of
//! version 2.1.2. Writes the results next to the program.

mod baseline;
mod report;
mod system;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use image::RgbaImage;
use report::{reopen, work, Failure, Halted, Piece, Report};
use serde_json::{json, Map, Value};
use upn_engine::gpu::{self, Gpu, GpuInfo};
use upn_engine::graph::Graph;
use upn_engine::ncnn::{self, Layer};
use upn_engine::runner::{Model, Tuning};
use upn_engine::upscale::Upscaler;
use upn_engine::{measure, synthetic};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
/// 30 seconds with 30 frames per second in 300 seconds. 15 of them are left
/// for starting, decoding and finishing the file.
const FRAMES: f64 = 900.0;
const SECONDS_PER_FRAME: f64 = (300.0 - 15.0) / FRAMES;
const SECONDS_PER_PICTURE: f64 = 10.0;

#[derive(Default)]
struct Options {
    /// Small sizes, to test the program itself.
    quick: bool,
    skip_baseline: bool,
    gpu: Option<usize>,
    /// Off unless asked for, so that start-up is measured like on a new PC.
    pipeline_cache: Option<PathBuf>,
    no_pause: bool,
}

fn options() -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => options.quick = true,
            "--skip-baseline" => options.skip_baseline = true,
            "--no-pause" => options.no_pause = true,
            "--gpu" => {
                let index = args.next().and_then(|value| value.parse().ok());
                options.gpu = Some(index.ok_or("--gpu には番号を指定してください")?);
            }
            "--pipeline-cache" => {
                let file = args.next().ok_or("--pipeline-cache にはファイル名を指定してください")?;
                options.pipeline_cache = Some(file.into());
            }
            _ => {
                return Err(format!(
                    "不明なオプション: {arg}\n使い方: upn-bench [--gpu 番号] [--skip-baseline] [--quick] [--no-pause] [--pipeline-cache ファイル]"
                ))
            }
        }
    }
    Ok(options)
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    let result = run(&options);
    // A stopped measurement has already said why.
    if let Some(error) = result.as_ref().err().filter(|e| !e.is::<Halted>()) {
        eprintln!("\n計測できませんでした: {error}");
    }
    // Started with a double click, the window would close at once.
    if !options.no_pause {
        print!("\nEnterキーを押すと終了します。");
        let _ = std::io::stdout().flush();
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    std::process::exit(i32::from(result.is_err()));
}

/// The folder with the models: next to the program or the repository.
fn find_root() -> Result<PathBuf, Failure> {
    let program = std::env::current_exe()?;
    let beside = program.parent().map(Path::to_path_buf);
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    [beside, Some(repository)]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("models/realesr-animevideov3-x2.param").is_file())
        .ok_or_else(|| {
            "models フォルダーが見つかりません。ZIPをすべて展開してから実行してください。".into()
        })
}

/// A picture with detail everywhere, so that saving it takes realistic time.
fn picture(width: u32, height: u32) -> RgbaImage {
    let mut random = 1u32;
    RgbaImage::from_fn(width, height, |x, y| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (random >> 28) as f32;
        let (x, y) = (x as f32, y as f32);
        let wave = |a: f32, b: f32| ((x * a + y * b).sin() * 70.0 + 120.0 + noise) as u8;
        image::Rgba([
            wave(0.031, 0.012),
            wave(0.007, 0.051),
            wave(0.09, 0.043),
            255,
        ])
    })
}

fn describe(info: &GpuInfo) -> Value {
    json!({
        "name": info.name,
        "vendor": format!("{:#06x}", info.vendor_id),
        "device": format!("{:#06x}", info.device_id),
        "kind": format!("{:?}", info.kind),
        "vulkan": info.api_version,
        "driver": info.driver,
        "fp16": info.fp16,
        "subgroup_size": info.subgroup_size,
        "subgroup_range": info.subgroup_range.map(|(a, b)| [a, b]),
        "integer_dot_product": info.integer_dot_product,
        "cooperative_matrix": info.cooperative_matrix,
        "max_buffer_range": info.max_buffer_range,
        "max_allocation": info.max_allocation,
        "heaps": info.heaps.iter()
            .map(|(bytes, local)| json!({"mb": bytes >> 20, "local": local}))
            .collect::<Vec<_>>(),
        "shared_memory": info.shared_memory,
        "video_extensions": info.video_extensions,
    })
}

fn tune(
    gpu: &Gpu,
    name: &str,
    layers: &[Layer],
    quick: bool,
    results: &mut Map<String, Value>,
    piece: &mut Piece,
) -> Result<Tuning, Failure> {
    let (size, groups) = if quick {
        ([64, 32], &measure::GROUPS[..1])
    } else {
        ([640, 360], measure::GROUPS)
    };
    let candidates = measure::tune(gpu, layers, size, groups, &mut |shader, group| {
        piece.now(format!(
            "計算方法の調整 {name}: {shader} {}x{}",
            group[0], group[1]
        ));
    })?;
    let best = candidates.first().ok_or("使えるシェーダーがありません")?;
    println!(
        "  {name}: {} / {}x{}（{:.1} ms、最も遅い組み合わせは {:.1} ms）",
        best.shader,
        best.tuning.group[0],
        best.tuning.group[1],
        best.seconds * 1e3,
        candidates.last().map_or(0.0, |c| c.seconds) * 1e3,
    );
    let all: Vec<Value> = candidates
        .iter()
        .map(|c| json!({"shader": c.shader, "group": c.tuning.group, "ms": c.seconds * 1e3}))
        .collect();
    results.insert(name.into(), json!(all));
    Ok(best.tuning)
}

struct Timing {
    /// Loading weights, creating pipelines and buffers, first picture.
    first: f64,
    /// Typical picture after that.
    usual: f64,
    /// The last pictures, when the PC may have become hot.
    last: f64,
    count: usize,
}

/// Upscale the same picture for at least `duration`, copies included.
fn time_model(
    gpu: &Gpu,
    layers: &[Layer],
    tuning: Tuning,
    picture: &RgbaImage,
    duration: Duration,
    detail: &mut String,
) -> Result<Timing, Failure> {
    let (width, height) = picture.dimensions();
    let began = Instant::now();
    *detail = "モデルの準備".into();
    let model = Model::new(gpu, Graph::new(layers)?, tuning)?;
    let mut upscaler = Upscaler::new(gpu, model);
    let mut once = || -> Result<f64, Failure> {
        let start = Instant::now();
        upscaler.run(picture, width, height, 0, &mut |_| true)?;
        Ok(start.elapsed().as_secs_f64())
    };
    *detail = "1枚目".into();
    once()?;
    let first = began.elapsed().as_secs_f64();
    let mut times = Vec::new();
    let start = Instant::now();
    while times.len() < 2 || start.elapsed() < duration {
        let seconds = began.elapsed().as_secs_f64();
        *detail = format!("{}枚目（開始から {seconds:.1} 秒）", times.len() + 2);
        times.push(once()?);
    }
    let tail = &times[times.len() - times.len().div_ceil(5)..];
    let last = tail.iter().sum::<f64>() / tail.len() as f64;
    let count = times.len();
    times.sort_by(f64::total_cmp);
    Ok(Timing {
        first,
        usual: times[count / 2],
        last,
        count,
    })
}

fn open(index: usize, options: &Options) -> upn_engine::Result<Gpu> {
    match &options.pipeline_cache {
        Some(file) => Gpu::open_cached(index, file),
        None => Gpu::open(index),
    }
}

fn run(options: &Options) -> Result<(), Failure> {
    let started = Instant::now();
    let root = find_root()?;
    println!(
        "Upscayl-Next 速度計測ツール {}\n",
        env!("CARGO_PKG_VERSION")
    );

    let pc = system::read();
    println!("PC: {} / {}スレッド / {}", pc.cpu, pc.threads, pc.os);
    if pc.on_battery == Some(true) {
        println!("※ バッテリーで動作中です。電源につないで、もう一度実行してください。");
    }
    let gpus = gpu::list()?;
    for info in &gpus {
        println!(
            "GPU {}: {} / Vulkan {} / {} / FP16 {}",
            info.index,
            info.name,
            info.api_version,
            info.driver,
            if info.fp16 { "対応" } else { "非対応" },
        );
    }
    let index = match options.gpu.or_else(|| gpu::default_gpu(&gpus)) {
        Some(index) if index < gpus.len() => index,
        _ => return Err("使えるGPUがありません".into()),
    };
    println!("→ GPU {index} を計測します。数分かかります。ほかのアプリは閉じておいてください。\n");
    if options.quick {
        println!("※ 動作確認モードです。小さな画像を使うので、数値は目標と比べられません。\n");
    }
    let mut gpu = open(index, options)?;
    let mut report = Report::new()?;
    report.add("version", json!(env!("CARGO_PKG_VERSION")))?;
    report.add("quick", json!(options.quick))?;
    report.add(
        "pc",
        json!({
            "cpu": pc.cpu, "threads": pc.threads, "os": pc.os,
            "memory_gb": pc.memory_gb, "on_battery": pc.on_battery,
        }),
    )?;
    report.add("gpus", gpus.iter().map(describe).collect())?;
    report.add("gpu", json!(index))?;

    println!("[1/4] GPUの基本性能");
    let mut peaks = Map::new();
    for (name, fp16) in [("fp32", false), ("fp16", true)] {
        if fp16 && !gpu.info.fp16 {
            continue;
        }
        let label = name.to_uppercase();
        let result = work(&mut report, format!("基本性能 {label}"), |_| {
            Ok(measure::peak(&gpu, fp16)? / 1e12)
        })?;
        match result {
            Ok(peak) => {
                println!("  {label}: {peak:.2} TFLOPS");
                peaks.insert(name.into(), json!(peak));
            }
            Err(error) => {
                println!("  {label}: 失敗（{error}）");
                peaks.insert(name.into(), json!({ "error": error.to_string() }));
                // Saved first: reopening may end the run.
                report.add("peak_tflops", Value::Object(peaks.clone()))?;
                gpu = reopen(&mut report, || open(index, options))?;
            }
        }
        report.add("peak_tflops", Value::Object(peaks.clone()))?;
    }

    println!("[2/4] 最も速い計算方法を探す");
    let mut tunings = Map::new();
    let mut best = Vec::new();
    for (name, layers) in [
        ("small", synthetic::compact(32, 8, 2)),
        ("large", synthetic::rrdb_x2(1)),
    ] {
        let result = work(
            &mut report,
            format!("計算方法の調整 {name}"),
            |piece| tune(&gpu, name, &layers, options.quick, &mut tunings, piece),
        )?;
        best.push(match result {
            Ok(tuning) => tuning,
            Err(error) => {
                println!("  {name}: 失敗（{error}）");
                tunings.insert(name.into(), json!({ "error": error.to_string() }));
                report.add("tuning", Value::Object(tunings.clone()))?;
                gpu = reopen(&mut report, || open(index, options))?;
                Tuning::default()
            }
        });
        report.add("tuning", Value::Object(tunings.clone()))?;
    }

    println!("[3/4] 新エンジン（720p → 1440p）");
    let source = if options.quick {
        picture(64, 36)
    } else {
        picture(WIDTH, HEIGHT)
    };
    let usual = Duration::from_secs(if options.quick { 0 } else { 4 });
    // Long enough for the PC to become hot, for the most likely model.
    let long = Duration::from_secs(if options.quick { 0 } else { 40 });
    let compact = |features, depth| synthetic::compact(features, depth, 2);
    let anime = ncnn::load(&root.join("models"), "realesr-animevideov3-x2")?;
    let mut tests = vec![
        ("video", "小型 24ch".to_string(), compact(24, 8), usual),
        (
            "video",
            "小型 32ch（連続運転）".into(),
            compact(32, 8),
            long,
        ),
        ("video", "小型 48ch".into(), compact(48, 8), usual),
        ("video", "小型 64ch・16層".into(), compact(64, 16), usual),
        ("video", "現行の動画用モデル".into(), anime, usual),
    ];
    let blocks: &[usize] = if options.quick { &[1] } else { &[6, 12, 23] };
    for &blocks in blocks {
        let name = format!("x2専用 {blocks}段");
        tests.push(("picture", name, synthetic::rrdb_x2(blocks), usual));
    }
    let mut models = Vec::new();
    for (kind, name, layers, duration) in &tests {
        let video = *kind == "video";
        if models.is_empty() {
            println!("  動画用（目標: 1コマ {SECONDS_PER_FRAME:.3} 秒以内、拡大処理のみ）");
        } else if !video && models.iter().all(|m: &Value| m["kind"] == "video") {
            println!("  画像用（目標: {SECONDS_PER_PICTURE:.0} 秒以内、読み書きを除く）");
        }
        let tuning = best[usize::from(!video)];
        let result = work(&mut report, format!("新エンジン {name}"), |piece| {
            let detail = &mut piece.detail;
            let time = time_model(&gpu, layers, tuning, &source, *duration, detail)?;
            Ok((record(kind, name, layers, &time)?, time))
        })?;
        let (value, time) = match result {
            Ok(result) => result,
            Err(error) => {
                println!("    × {name}: 失敗（{error}）");
                models.push(json!({"kind": kind, "name": name, "error": error.to_string()}));
                report.add("models", json!(models))?;
                gpu = reopen(&mut report, || open(index, options))?;
                continue;
            }
        };
        let reached = if video {
            time.last <= SECONDS_PER_FRAME
        } else {
            // One second for reading and writing the files.
            time.first <= SECONDS_PER_PICTURE - 1.0
        };
        let mark = match (options.quick, reached) {
            (true, _) => "-",
            (_, true) => "○",
            (_, false) => "×",
        };
        if video {
            println!(
                "    {mark} {name}: {:.3} 秒（30秒の映像なら約 {:.0} 秒）",
                time.last,
                time.last * FRAMES + 15.0,
            );
        } else {
            println!(
                "    {mark} {name}: 起動直後 {:.1} 秒、2枚目から {:.1} 秒",
                time.first, time.usual,
            );
        }
        models.push(value);
        report.add("models", json!(models))?;
    }

    println!("[4/4] 現行エンジン（v2.1.2と同じ設定）");
    let baseline = baseline::Baseline::find(&root, &root.join("models"), index)
        .filter(|_| !options.skip_baseline);
    if let Some(baseline) = baseline {
        let limit = Duration::from_secs(240);
        let count = if options.quick { 2 } else { 12 };
        // The standard model is only part of the package, not of models/.
        let standard = ["upscayl-standard-4x", "realesr-animevideov3-x4"]
            .into_iter()
            .find(|name| root.join(format!("models/{name}.param")).is_file())
            .ok_or("現行のモデルがありません")?;
        let mut results = Map::new();
        for (key, label, name) in [
            ("picture", "画像", standard),
            ("frame", "動画1コマ", "realesr-animevideov3-x2"),
        ] {
            let result = work(
                &mut report,
                format!("現行エンジン {label} {name}"),
                |_| {
                    if key == "picture" {
                        baseline.picture(name, &source, limit)
                    } else {
                        baseline.frames(name, &source, count, limit)
                    }
                },
            )?;
            let value = match result {
                Ok(seconds) => {
                    println!("  {label} {name}: {seconds:.2} 秒");
                    json!({"model": name, "seconds": seconds})
                }
                Err(error) => {
                    println!("  {label} {name}: 失敗（{error}）");
                    json!({"model": name, "error": error.to_string()})
                }
            };
            results.insert(key.into(), value);
            report.add("baseline", Value::Object(results.clone()))?;
        }
    } else {
        println!("  省略しました。");
    }
    report.add("total_seconds", json!(started.elapsed().as_secs_f64()))?;

    println!("\n結果を保存しました: {}", report.file.display());
    println!("このファイルを送ってください。名前やファイルの一覧などの個人情報は含みません。");
    Ok(())
}

fn record(kind: &str, name: &str, layers: &[Layer], time: &Timing) -> Result<Value, Failure> {
    let macs = Graph::new(layers)?.macs_per_pixel() * f64::from(WIDTH * HEIGHT);
    Ok(json!({
        "kind": kind,
        "name": name,
        "tflop_720p": 2.0 * macs / 1e12,
        "first_seconds": time.first,
        "seconds": time.usual,
        "last_seconds": time.last,
        "runs": time.count,
    }))
}
