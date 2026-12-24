//! cargo run --release --example video -p upn-media -- \
//!     [--ffmpeg <path>] <in> <model folder> <model> <out.mp4> [encoder]
//!
//! ffprobe is expected next to ffmpeg. The general argument building of the app
//! (colours, HDR, trimming, containers) is not part of this example.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use upn_engine::upscale::Upscaler;
use upn_engine::{gpu, graph::Graph, ncnn, runner::Model};
use upn_media::frames::{Decoder, Encoder, PixelFormat};
use upn_media::pipeline::{self, Config};

type AnyError = Box<dyn std::error::Error>;

const EXACT: &str = "flags=accurate_rnd+full_chroma_int";

struct Video {
    width: u32,
    height: u32,
    rate: String,
    matrix: &'static str,
    range: &'static str,
}

fn probe(ffmpeg: &Path, input: &str) -> Result<Video, AnyError> {
    let name = ffmpeg.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ffprobe = ffmpeg.with_file_name(name.replace("ffmpeg", "ffprobe"));
    let output = Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "V:0", "-show_entries"])
        .arg("stream=width,height,avg_frame_rate,color_space,color_range:stream_side_data=rotation")
        .args(["-of", "default=nw=1", input])
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let values: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.trim().split_once('='))
        .collect();
    let number = |key: &str| values.get(key).and_then(|v| v.parse::<i64>().ok());
    let (Some(mut width), Some(mut height)) = (number("width"), number("height")) else {
        let log = String::from_utf8_lossy(&output.stderr);
        return Err(format!("no video in {input}: {log}").into());
    };
    // FFmpeg turns rotated videos upright while decoding.
    if number("rotation").is_some_and(|r| r.rem_euclid(180) == 90) {
        std::mem::swap(&mut width, &mut height);
    }
    let rate = values
        .get("avg_frame_rate")
        .filter(|rate| !rate.starts_with('0'))
        .unwrap_or(&"30/1");
    let matrix = match values.get("color_space").copied() {
        Some("bt709") => "bt709",
        Some("bt470bg" | "smpte170m") => "bt601",
        Some("bt2020nc" | "bt2020c") => "bt2020",
        _ if height >= 720 => "bt709",
        _ => "bt601",
    };
    Ok(Video {
        width: width.try_into()?,
        height: height.try_into()?,
        rate: rate.to_string(),
        matrix,
        range: match values.get("color_range") {
            Some(&"pc") => "pc",
            _ => "tv",
        },
    })
}

/// The quality "balanced" of v2.
fn encoder_args(encoder: &str) -> &'static str {
    match encoder {
        "h264_nvenc" => "-preset p4 -rc vbr -cq 19 -b:v 0",
        "h264_amf" => "-quality balanced -rc cqp -qp_i 19 -qp_p 19",
        "h264_qsv" => "-preset faster -global_quality 20",
        "libx264" => "-preset fast -crf 18",
        _ => "",
    }
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split_whitespace().map(String::from)
}

fn main() {
    if let Err(error) = work() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn work() -> Result<(), AnyError> {
    let start = Instant::now();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut ffmpeg = PathBuf::from("ffmpeg");
    if let Some(at) = args.iter().position(|a| a == "--ffmpeg") {
        ffmpeg = args.get(at + 1).ok_or("--ffmpeg needs a path")?.into();
        args.drain(at..at + 2);
    }
    let (input, folder, name, output, encoder) = match &args[..] {
        [input, folder, name, output] => (input, folder, name, output, "libx264"),
        [input, folder, name, output, encoder] => (input, folder, name, output, &encoder[..]),
        _ => return Err("arguments: <in> <model folder> <model> <out> [encoder]".into()),
    };
    let video = probe(&ffmpeg, input)?;
    let (width, height) = (video.width, video.height);

    let gpus = gpu::list()?;
    let gpu = gpu::Gpu::open(gpu::default_gpu(&gpus).ok_or("no GPU")?)?;
    let graph = Graph::new(&ncnn::load(folder.as_ref(), name)?)?;
    let scale = graph.scale;
    let mut upscaler = Upscaler::new(&gpu, Model::new(&gpu, graph, Default::default())?);
    let tile = upscaler.default_tile(width, height)?;
    let loaded = start.elapsed();

    let format = PixelFormat::Rgba8;
    let mut decode: Vec<String> = words("-v error -nostdin -threads 0 -hwaccel auto -i").collect();
    decode.push(input.clone());
    decode.extend(["-map".into(), "0:V:0".into(), "-vf".into()]);
    decode.push(format!(
        "fps={},scale=in_color_matrix={}:in_range={}:{EXACT},format={}",
        video.rate,
        video.matrix,
        video.range,
        format.ffmpeg_name()
    ));
    decode.extend(words("-f rawvideo pipe:1"));

    let mut encode: Vec<String> = words(&format!(
        "-v error -y -threads 0 -f rawvideo -pix_fmt {} -s {}x{} -framerate {} -i pipe:0 -i",
        format.ffmpeg_name(),
        width * scale,
        height * scale,
        video.rate
    ))
    .collect();
    encode.push(input.clone());
    encode.extend(words("-map 0:v:0 -map 1:a? -c:a copy -vf"));
    encode.push(format!(
        "pad=ceil(iw/2)*2:ceil(ih/2)*2,scale=out_color_matrix=bt709:out_range=tv:{EXACT},\
         format=yuv420p,setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709"
    ));
    encode.extend(["-c:v".into(), encoder.to_string()]);
    encode.extend(words(encoder_args(encoder)));
    encode.extend(words(
        "-pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
         -color_range tv -movflags +faststart",
    ));
    encode.push(output.clone());

    let mut gpu_seconds = 0.0;
    let stats = pipeline::run(
        Decoder::spawn(&ffmpeg, &decode)?,
        Encoder::spawn(&ffmpeg, &encode)?,
        Config::new(
            format.frame_bytes(width, height),
            format.frame_bytes(width * scale, height * scale),
        ),
        |_, frame, result| {
            upscaler.run_into(frame, width, height, tile, &mut |_| true, result)?;
            gpu_seconds += upscaler.image_seconds().unwrap_or(0.0);
            Ok(())
        },
        |_| true,
    )?;

    let frames = stats.frames.max(1) as f64;
    let seconds = stats.total.as_secs_f64();
    let process = stats.process.as_secs_f64();
    println!(
        "{width}x{height} x{scale}, tile {tile}, {} frames, {encoder} on {}",
        stats.frames, gpu.info.name
    );
    println!(
        "total {:.2} s (loading {:.2} s, pipeline {seconds:.2} s), {:.4} s per frame",
        start.elapsed().as_secs_f64(),
        loaded.as_secs_f64(),
        seconds / frames
    );
    println!(
        "GPU busy {gpu_seconds:.2} s: {:.1}% of the pipeline, {:.1}% of the frame function \
         ({process:.2} s, {:.2} ms per frame outside of the GPU)",
        100.0 * gpu_seconds / seconds,
        100.0 * gpu_seconds / process,
        1000.0 * (process - gpu_seconds) / frames
    );
    println!(
        "waited for the reader {:.2} s, for the writer {:.2} s, for the end of the encoder {:.2} s",
        stats.wait_for_source.as_secs_f64(),
        stats.wait_for_sink.as_secs_f64(),
        stats.drain.as_secs_f64()
    );
    Ok(())
}
