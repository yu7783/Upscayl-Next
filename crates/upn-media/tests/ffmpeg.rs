//! The pipeline with real FFmpeg processes, only with lossless formats.
//! Skipped if there is no `ffmpeg` on the PATH.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use upn_media::error::Role;
use upn_media::frames::{Decoder, Encoder, PixelFormat};
use upn_media::pipeline::{run, Config};
use upn_media::Error;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FRAMES: u64 = 24;
const BYTES: usize = (WIDTH * HEIGHT * 4) as usize;

fn ffmpeg() -> Option<&'static Path> {
    let found = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !found {
        eprintln!("skipped: there is no ffmpeg on the PATH");
    }
    found.then(|| Path::new("ffmpeg"))
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

/// Arguments that decode `input` (options and file) to raw RGBA.
fn decode(input: &[&str]) -> Vec<String> {
    let mut args = words("-v error -nostdin");
    args.extend(input.iter().map(|&s| s.to_string()));
    let format = PixelFormat::Rgba8.ffmpeg_name();
    args.extend(words(&format!("-f rawvideo -pix_fmt {format} pipe:1")));
    args
}

fn encode(codec: &str, output: &Path) -> Vec<String> {
    let mut args = words(&format!(
        "-v error -y -f rawvideo -pix_fmt rgba -s {WIDTH}x{HEIGHT} -r 30 -i pipe:0 \
         -c:v {codec} -pix_fmt bgra"
    ));
    args.push(output.to_string_lossy().into_owned());
    args
}

fn source_filter() -> String {
    format!("testsrc2=size={WIDTH}x{HEIGHT}:rate=30")
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("upn-media-{}-{name}", std::process::id()))
}

/// All frames that FFmpeg decodes from these arguments.
fn all_frames(program: &Path, args: &[String]) -> Vec<Vec<u8>> {
    let mut decoder = Decoder::spawn(program, args).unwrap();
    let mut frames = Vec::new();
    loop {
        let mut frame = vec![0; BYTES];
        if !decoder.read_frame(&mut frame).unwrap() {
            return frames;
        }
        frames.push(frame);
    }
}

#[test]
fn frames_go_through_unchanged_by_the_pipes() {
    let Some(program) = ffmpeg() else { return };
    let filter = source_filter();
    let seconds = format!("{}", FRAMES as f64 / 30.0);
    let args = decode(&["-f", "lavfi", "-t", &seconds, "-i", &filter]);
    let expected = all_frames(program, &args);
    assert_eq!(expected.len() as u64, FRAMES);

    let output = scratch("invert.mkv");
    let stats = run(
        Decoder::spawn(program, &args).unwrap(),
        Encoder::spawn(program, &encode("ffv1", &output)).unwrap(),
        Config::new(BYTES, BYTES),
        |_, input, output| {
            for (to, from) in output.chunks_exact_mut(4).zip(input.chunks_exact(4)) {
                to.copy_from_slice(&[!from[0], !from[1], !from[2], 255]);
            }
            Ok(())
        },
        |_| true,
    )
    .unwrap();
    assert_eq!(stats.frames, FRAMES);

    let file = output.to_string_lossy();
    let written = all_frames(program, &decode(&["-i", &file]));
    std::fs::remove_file(&output).unwrap();
    assert_eq!(written.len(), expected.len());
    for (index, (written, expected)) in written.iter().zip(&expected).enumerate() {
        let inverted = written
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .all(|(a, b)| a[..3] == [!b[0], !b[1], !b[2]]);
        assert!(inverted, "frame {index}");
    }
}

fn copy(_: u64, input: &[u8], output: &mut [u8]) -> upn_media::Result<()> {
    output.copy_from_slice(input);
    Ok(())
}

/// Endless, so that only a failure or a cancellation ends the run.
fn endless(program: &Path) -> Decoder {
    let filter = source_filter();
    Decoder::spawn(program, &decode(&["-f", "lavfi", "-i", &filter])).unwrap()
}

#[test]
fn errors_carry_the_text_of_ffmpeg() {
    let Some(program) = ffmpeg() else { return };
    let output = scratch("error.mkv");
    let sink = Encoder::spawn(program, &encode("no_such_codec", &output)).unwrap();
    let error = run(
        endless(program),
        sink,
        Config::new(BYTES, BYTES),
        copy,
        |_| true,
    )
    .unwrap_err();
    assert!(
        matches!(&error, Error::Ffmpeg { role: Role::Encoder, log, .. } if log.contains("no_such_codec")),
        "{error}"
    );

    let source = Decoder::spawn(program, &decode(&["-i", "no-such-input.mkv"])).unwrap();
    let sink = Encoder::spawn(program, &encode("ffv1", &output)).unwrap();
    let error = run(source, sink, Config::new(BYTES, BYTES), copy, |_| true).unwrap_err();
    assert!(
        matches!(&error, Error::Ffmpeg { role: Role::Decoder, log, .. } if log.contains("no-such-input")),
        "{error}"
    );
    let _ = std::fs::remove_file(&output);
}

#[test]
fn a_partial_frame_is_an_error() {
    let Some(program) = ffmpeg() else { return };
    let filter = source_filter();
    let args = decode(&["-f", "lavfi", "-t", "0.1", "-i", &filter]);
    let mut decoder = Decoder::spawn(program, &args).unwrap();
    let mut frame = vec![0; BYTES * 2];
    assert!(decoder.read_frame(&mut frame).unwrap());
    let error = decoder.read_frame(&mut frame).unwrap_err();
    assert!(
        matches!(error, Error::PartialFrame { got: BYTES, .. }),
        "{error}"
    );
}

#[test]
fn cancelling_ends_both_processes() {
    let Some(program) = ffmpeg() else { return };
    let output = scratch("cancel.mkv");
    let sink = Encoder::spawn(program, &encode("ffv1", &output)).unwrap();
    let start = Instant::now();
    let result = run(
        endless(program),
        sink,
        Config::new(BYTES, BYTES),
        copy,
        |_| start.elapsed() < Duration::from_millis(500),
    );
    assert!(matches!(result, Err(Error::Stopped)), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(10));
    // Removing an open file fails on Windows: the encoder is gone.
    let _ = std::fs::remove_file(&output);
    assert!(!output.exists());
}
