//! What FFprobe says about a video.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::jobs::JobContext;
use crate::process;
use crate::types::{SourceStreams, VideoMediaInfo, VideoSourceColor};

/// A probed video. `sar` is the sample aspect ratio of the decoded picture,
/// none for square pixels; `stream` is the index of the video stream.
#[derive(Debug, Clone, Default)]
pub struct Media {
    pub info: VideoMediaInfo,
    pub stream: u64,
    pub sar: Option<(u32, u32)>,
}

/// None when the file cannot be read as a video.
pub fn probe(ffprobe: &Path, file: &Path, job: Option<&JobContext>) -> Option<Media> {
    let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    let mut command = process::command(ffprobe);
    command
        .args(["-v", "error", "-print_format", "json"])
        .args(["-show_format", "-show_streams"])
        .arg(file);
    let result = process::run(command, Duration::from_secs(15), job).ok()?;
    if !result.status.success() {
        return None;
    }
    let data: Value = serde_json::from_slice(&result.stdout).ok()?;
    let mut media = parse(&data)?;
    media.info.path = file.to_string_lossy().into_owned();
    media.info.file_size = meta.len();
    Some(media)
}

/// Numbers come as text in most fields of FFprobe.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

fn parse(data: &Value) -> Option<Media> {
    let streams = data["streams"].as_array()?;
    // Cover art is listed as a video stream too.
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_u64() != Some(1)
    })?;
    let (mut width, mut height) = (
        video["width"].as_u64()? as u32,
        video["height"].as_u64()? as u32,
    );
    let stored_height = height;
    let turned = matches!(rotation(video), 90 | 270);
    if turned {
        std::mem::swap(&mut width, &mut height);
    }
    let duration = number(&data["format"]["duration"])
        .filter(|&d| d > 0.0)
        .or_else(|| number(&video["duration"]).filter(|&d| d > 0.0))
        .unwrap_or(0.0);
    let nb_frames = number(&video["nb_frames"]).unwrap_or(0.0);
    let (fps, fps_rational) = frame_rate(
        video["avg_frame_rate"].as_str(),
        video["r_frame_rate"].as_str(),
        nb_frames,
        duration,
    );
    let estimated_frames = if duration > 0.0 {
        (duration * fps).round().max(1.0) as u64
    } else {
        nb_frames.max(0.0).round() as u64
    };
    let of_kind = |kind: &str| -> Vec<Option<String>> {
        streams
            .iter()
            .filter(|s| s["codec_type"] == kind)
            .map(|s| s["codec_name"].as_str().map(str::to_string))
            .collect()
    };
    let audio = of_kind("audio");
    let sar = video["sample_aspect_ratio"]
        .as_str()
        .and_then(|text| text.split_once(':'))
        .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)))
        .filter(|&(n, d)| n > 0 && d > 0 && n != d)
        .map(|(n, d)| if turned { (d, n) } else { (n, d) });
    Some(Media {
        stream: video["index"].as_u64().unwrap_or(0),
        sar,
        info: VideoMediaInfo {
            width,
            height,
            fps,
            fps_rational,
            duration,
            estimated_frames,
            has_audio: !audio.is_empty(),
            video_codec: video["codec_name"].as_str().map(str::to_string),
            audio_codec: audio.first().cloned().flatten(),
            source_streams: Some(SourceStreams {
                subtitles: of_kind("subtitle"),
                attachments: of_kind("attachment").len() as u32,
                audio,
            }),
            color: Some(color(video, stored_height)),
            ..Default::default()
        },
    })
}

fn rotation(video: &Value) -> u64 {
    if let Some(tag) = number(&video["tags"]["rotate"]).filter(|&n| n != 0.0) {
        return (tag.abs() as u64) % 360;
    }
    video["side_data_list"]
        .as_array()
        .and_then(|list| list.iter().find_map(|item| item["rotation"].as_f64()))
        .map_or(0, |r| (r.round().abs() as u64) % 360)
}

/// How the colours of the stream are stored, with the guesses of version 2.
fn color(video: &Value, height: u32) -> VideoSourceColor {
    let text = |key: &str| video[key].as_str().unwrap_or("");
    let pix = text("pix_fmt");
    let rgb = [
        "rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr", "pal8", "x2rgb", "x2bgr",
    ]
    .iter()
    .any(|start| pix.starts_with(start));
    let matrix = match text("color_space") {
        _ if rgb => "rgb",
        "bt709" => "bt709",
        "bt470bg" | "smpte170m" => "bt601",
        "fcc" => "fcc",
        "smpte240m" => "smpte240m",
        "bt2020nc" | "bt2020c" => "bt2020",
        "gbr" => "rgb",
        _ if height >= 720 => "bt709",
        _ => "bt601",
    };
    let full = text("color_range") == "pc" || pix.starts_with("yuvj");
    let chroma = if rgb || pix.contains("444") {
        "444"
    } else if pix.contains("422") {
        "422"
    } else {
        "420"
    };
    let named = |key: &str| video[key].as_str().map(str::to_string);
    VideoSourceColor {
        matrix: matrix.into(),
        range: if full { "pc" } else { "tv" }.into(),
        transfer: named("color_transfer"),
        primaries: named("color_primaries"),
        chroma: chroma.into(),
    }
}

pub fn is_hdr(color: &VideoSourceColor) -> bool {
    matches!(
        color.transfer.as_deref(),
        Some("smpte2084" | "arib-std-b67")
    )
}

/// 3 decimals without trailing zeros.
fn short(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn usable(fps: f64) -> bool {
    (1.0..=240.0).contains(&fps)
}

/// The rate and its exact text for FFmpeg. The average comes first: for videos
/// with a variable rate the other field holds the time base.
pub fn frame_rate(
    average: Option<&str>,
    real: Option<&str>,
    nb_frames: f64,
    duration: f64,
) -> (f64, String) {
    let parse = |text: &str| -> Option<(f64, String)> {
        let text = text.trim();
        if let Some((n, d)) = text.split_once('/') {
            let (n, d) = (n.parse::<f64>().ok()?, d.parse::<f64>().ok()?);
            if n <= 0.0 || d <= 0.0 || !usable(n / d) {
                return None;
            }
            return Some((n / d, format!("{}/{}", n.round(), d.round())));
        }
        let value: f64 = text.parse().ok().filter(|&v| usable(v))?;
        let rational = if value.fract() == 0.0 {
            format!("{value}/1")
        } else {
            short(value)
        };
        Some((value, rational))
    };
    if let Some(found) = average.and_then(parse).or_else(|| real.and_then(parse)) {
        return found;
    }
    if nb_frames > 0.0 && duration > 0.0 && usable(nb_frames / duration) {
        let text = short(nb_frames / duration);
        return (text.parse().unwrap_or(30.0), text);
    }
    (30.0, "30/1".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn frame_rates_as_version_2() {
        let rate = |a, r| frame_rate(Some(a), Some(r), 0.0, 0.0).1;
        assert_eq!(rate("30000/1001", "30000/1001"), "30000/1001");
        assert_eq!(rate("24/1", "90000/1"), "24/1");
        assert_eq!(rate("0/0", "25"), "25/1");
        assert_eq!(rate("29.970", "0/0"), "29.97");
        assert_eq!(rate("90000/1", "1000/1"), "30/1");
        assert_eq!(frame_rate(None, None, 240.0, 10.0), (24.0, "24".into()));
    }

    #[test]
    fn cover_art_rotation_pixel_shape_and_colour() {
        let media = parse(&json!({"format": {"duration": "2.0"}, "streams": [
            {"index": 0, "codec_type": "video", "width": 9, "height": 9,
             "disposition": {"attached_pic": 1}},
            {"index": 2, "codec_type": "video", "width": 720, "height": 480,
             "avg_frame_rate": "25/1", "sample_aspect_ratio": "8:9", "pix_fmt": "yuv420p",
             "side_data_list": [{"rotation": -90}]},
            {"index": 1, "codec_type": "audio", "codec_name": "aac"}
        ]}))
        .unwrap();
        assert_eq!(
            (media.stream, media.info.width, media.info.height),
            (2, 480, 720)
        );
        assert_eq!(media.sar, Some((9, 8)));
        assert_eq!(media.info.estimated_frames, 50);
        assert_eq!(media.info.color.unwrap().matrix, "bt601");
    }
}
