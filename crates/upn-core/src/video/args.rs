//! The arguments of FFmpeg and RIFE, and the settings that follow from the
//! request. Pure functions.

use std::ffi::OsString;
use std::path::Path;

use crate::types::{TimeRange, VideoSourceColor};

use super::probe::is_hdr;

pub const EXACT: &str = "flags=accurate_rnd+full_chroma_int";

/// Arguments as `Command` takes them.
#[derive(Debug, Clone, Default)]
pub struct Args(pub Vec<OsString>);

impl Args {
    pub fn add<const N: usize>(&mut self, items: [&str; N]) -> &mut Args {
        self.0.extend(items.iter().map(OsString::from));
        self
    }

    pub fn path(&mut self, path: &Path) -> &mut Args {
        self.0.push(path.as_os_str().to_os_string());
        self
    }

    pub fn extend(&mut self, items: &[String]) -> &mut Args {
        self.0.extend(items.iter().map(OsString::from));
        self
    }

    /// `-ss start -t duration`, each only when it is above 0.
    pub fn seek(&mut self, start: Option<f64>) -> &mut Args {
        if let Some(start) = start.filter(|&s| s.is_finite() && s > 0.0) {
            self.add(["-ss", &format!("{start:.3}")]);
        }
        self
    }

    pub fn length(&mut self, duration: Option<f64>) -> &mut Args {
        if let Some(duration) = duration.filter(|&d| d.is_finite() && d > 0.0) {
            self.add(["-t", &format!("{duration:.3}")]);
        }
        self
    }
}

/// The filters from the stored colours to RGB, as version 2 extracted frames.
/// Every conversion is explicit: else FFmpeg takes BT.601 for everything.
fn color_filters(color: &VideoSourceColor, tone_map: bool, size: (u32, u32)) -> Vec<String> {
    let (width, height) = size;
    let mut filters = Vec::new();
    if tone_map && is_hdr(color) {
        let transfer = color.transfer.as_deref().unwrap_or_default();
        let matrix = if color.matrix == "bt2020" {
            "2020_ncl"
        } else {
            "709"
        };
        let range = if color.range == "pc" {
            "full"
        } else {
            "limited"
        };
        filters.extend([
            format!("zscale=tin={transfer}:min={matrix}:pin=2020:rin={range}:t=linear:npl=100"),
            "format=gbrpf32le".into(),
            "zscale=p=709".into(),
            "tonemap=hable:desat=0".into(),
            "zscale=t=709:m=gbr:r=full".into(),
            "format=gbrp".into(),
            format!("scale={width}:{height}:{EXACT}"),
        ]);
    } else if color.matrix == "rgb" {
        filters.push(format!("scale={width}:{height}:{EXACT}"));
    } else {
        // The size is forced too: raw frames have no header that could say
        // that it changed.
        filters.push(format!(
            "scale={width}:{height}:in_color_matrix={}:in_range={}:{EXACT}",
            color.matrix, color.range
        ));
    }
    filters.push("format=rgba".into());
    filters
}

pub struct Decode<'a> {
    pub input: &'a Path,
    pub stream: u64,
    pub trim: Option<TimeRange>,
    pub fps: &'a str,
    pub color: &'a VideoSourceColor,
    pub tone_map: bool,
    /// Of the decoded picture, after rotation.
    pub size: (u32, u32),
}

/// Raw RGBA frames at a constant rate on the standard output.
pub fn decode(request: &Decode, hardware: bool) -> Args {
    let mut args = Args::default();
    args.add([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-threads",
        "0",
    ]);
    if hardware {
        // Not "auto" on Windows: it may decode with compute shaders (Vulkan),
        // which the upscaler then has to wait for. This one only uses the video
        // engine and leaves other codecs to the CPU.
        let how = if cfg!(windows) { "d3d11va" } else { "auto" };
        args.add(["-hwaccel", how]);
    }
    args.seek(request.trim.map(|t| t.start));
    args.add(["-i"]).path(request.input);
    args.length(request.trim.map(|t| t.end - t.start));
    // From time 0: a picture that starts after the sound is held until then,
    // else all of it would run early.
    let mut filters = vec![format!("fps={}:start_time=0", request.fps)];
    filters.extend(color_filters(request.color, request.tone_map, request.size));
    args.add(["-map", &format!("0:{}", request.stream)]);
    args.add(["-vf", &filters.join(",")]);
    // The rate is constant already; nothing may be dropped or repeated.
    args.add([
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ]);
    args
}

const LOSSLESS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub codec: &'static str,
    pub container: &'static str,
    pub quality: usize,
}

/// WebM holds only VP9; VP9 does not go into MP4.
pub fn profile(codec: &str, container: &str, quality: &str) -> Profile {
    let mut codec = match codec {
        "h265" => "h265",
        "vp9" => "vp9",
        _ => "h264",
    };
    let mut container = match container {
        "mkv" => "mkv",
        "webm" => "webm",
        _ => "mp4",
    };
    if codec == "vp9" && container == "mp4" {
        container = "webm";
    }
    if container == "webm" {
        codec = "vp9";
    }
    let quality = match quality {
        "high" => 0,
        "compact" => 2,
        // Not offered by the page: tests compare decoded frames with it.
        "lossless" => LOSSLESS,
        _ => 1,
    };
    Profile {
        codec,
        container,
        quality,
    }
}

impl Profile {
    pub fn software_encoder(&self) -> &'static str {
        match self.codec {
            "h265" => "libx265",
            "vp9" => "libvpx-vp9",
            _ => "libx264",
        }
    }

    pub fn audio(&self) -> (&'static str, &'static str) {
        if self.codec == "vp9" {
            ("libopus", "160k")
        } else {
            ("aac", "192k")
        }
    }
}

/// The encoder and its quality settings. `encoder` is the software encoder of
/// the profile or a hardware one.
fn video_codec(profile: &Profile, encoder: &str) -> Vec<String> {
    if profile.quality == LOSSLESS {
        // As fast as each encoder allows: only the bytes matter.
        let how: &[&str] = match encoder {
            "libvpx-vp9" => &[
                "-lossless",
                "1",
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-row-mt",
                "1",
            ],
            _ => &["-qp", "0", "-preset", "ultrafast"],
        };
        let args = ["-c:v", encoder];
        return args.iter().chain(how).map(|s| s.to_string()).collect();
    }
    let q = profile.quality;
    let hevc = profile.codec == "h265";
    let pick = |h264: [u32; 3], h265: [u32; 3]| if hevc { h265[q] } else { h264[q] }.to_string();
    let family = encoder.rsplit('_').next().unwrap_or_default();
    let mut args: Vec<String> = ["-c:v", encoder].map(String::from).to_vec();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    match family {
        "nvenc" => {
            let cq = pick([16, 19, 24], [18, 22, 27]);
            push(&["-preset", "p4", "-rc", "vbr", "-cq", &cq, "-b:v", "0"]);
        }
        "amf" => {
            let qp = pick([16, 19, 24], [18, 22, 27]);
            push(&[
                "-quality", "balanced", "-rc", "cqp", "-qp_i", &qp, "-qp_p", &qp,
            ]);
        }
        "qsv" => {
            let quality = pick([17, 20, 25], [19, 23, 28]);
            push(&["-preset", "faster", "-global_quality", &quality]);
        }
        "videotoolbox" => push(&["-q:v", &[75, 65, 50][q].to_string()]),
        _ if encoder == "libvpx-vp9" => {
            let crf = [24, 30, 36][q].to_string();
            push(&["-b:v", "0", "-crf", &crf, "-deadline", "good"]);
            push(&["-cpu-used", "4", "-row-mt", "1"]);
        }
        _ => {
            let crf = pick([16, 18, 23], [18, 22, 27]);
            push(&["-preset", "fast", "-crf", &crf]);
        }
    }
    if hevc {
        push(&["-tag:v", "hvc1"]);
    }
    args
}

/// `n/d` or a plain number, `factor` times.
pub fn scale_fps(rational: &str, factor: u32) -> String {
    if factor <= 1 {
        return rational.to_string();
    }
    if let Some((n, d)) = rational.split_once('/') {
        if let Ok(n) = n.parse::<u64>() {
            return format!("{}/{d}", n * u64::from(factor));
        }
    }
    match rational.parse::<f64>() {
        Ok(value) if value > 0.0 => {
            let text = format!("{:.3}", value * f64::from(factor));
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        _ => format!("{}/1", 30 * factor),
    }
}

pub struct Encode<'a> {
    /// Size of the frames on the pipe.
    pub input: (u32, u32),
    /// Size asked for, before padding to even sides.
    pub target: (u32, u32),
    /// Rate of the frames on the pipe.
    pub fps: &'a str,
    pub sar: Option<(u32, u32)>,
    /// Factor of FFmpeg's interpolation, 1 for none.
    pub interpolate: u32,
    pub profile: Profile,
    pub encoder: &'a str,
    /// Extra output arguments for audio and streams, and the input they need.
    pub streams: Option<&'a StreamInput>,
    /// A complete video, not one segment of it.
    pub whole: bool,
}

/// The original file as a second input, for audio, subtitles and chapters.
#[derive(Debug, Clone)]
pub struct StreamInput {
    pub input: std::path::PathBuf,
    pub trim: Option<TimeRange>,
    /// Arguments of `streams::build`, or none for "the audio, converted".
    pub args: Option<Vec<String>>,
}

/// The second input with its maps.
fn second_input(args: &mut Args, streams: &StreamInput) {
    args.seek(streams.trim.map(|t| t.start));
    args.length(streams.trim.map(|t| t.end - t.start));
    args.add(["-i"]).path(&streams.input);
    args.add(["-map", "0:v:0"]);
    match &streams.args {
        Some(maps) => args.extend(maps),
        None => args.add(["-map", "1:a?"]),
    };
}

fn audio_codec(args: &mut Args, streams: &StreamInput, profile: &Profile) {
    if streams.args.is_none() {
        let (codec, rate) = profile.audio();
        args.add(["-c:a", codec, "-b:a", rate]);
    }
}

pub fn filters(request: &Encode) -> String {
    let mut filters = Vec::new();
    if request.target != request.input {
        let (width, height) = request.target;
        filters.push(format!("scale={width}:{height}:flags=lanczos+accurate_rnd"));
    }
    filters.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".into());
    filters.push(format!("scale=out_color_matrix=bt709:out_range=tv:{EXACT}"));
    filters.push("format=yuv420p".into());
    filters
        .push("setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709".into());
    if let Some((n, d)) = request.sar {
        filters.push(format!("setsar={n}/{d}"));
    }
    if request.interpolate > 1 {
        let target = scale_fps(request.fps, request.interpolate);
        // How many frames minterpolate gives at the end differs between FFmpeg
        // versions, so it only paints over a track of exactly the right length.
        // yadif gives two frames for each one it gets; the second one needs
        // times that differ, also when there is only one picture.
        let double = "yadif=mode=send_field:deint=all";
        let length = if request.interpolate == 4 {
            let half = scale_fps(request.fps, 2);
            format!("{double},setpts=N/(({half})*TB),{double}")
        } else {
            double.to_string()
        };
        // minterpolate needs frames to look ahead to, more than enough of them
        // are repeated. The first one between two frames is one too many.
        filters.push(format!(
            "split[in][count];[count]{length}[length];\
             [in]tpad=stop_mode=clone:stop=8,\
             minterpolate=fps={target}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1,\
             select=not(eq(n\\,1)),setpts=N/(({target})*TB)[moved];\
             [length][moved]overlay=eof_action=endall"
        ));
    }
    filters.join(",")
}

/// Encode raw RGBA frames from the standard input into `output`.
pub fn encode(request: &Encode, output: &Path) -> Args {
    let mut args = Args::default();
    args.add(["-y", "-hide_banner", "-loglevel", "error", "-threads", "0"]);
    args.add(["-f", "rawvideo", "-pix_fmt", "rgba"]);
    let (width, height) = request.input;
    args.add(["-s", &format!("{width}x{height}")]);
    args.add(["-framerate", request.fps, "-i", "pipe:0"]);
    match request.streams {
        Some(streams) => second_input(&mut args, streams),
        None => {
            args.add(["-map", "0:v:0", "-an"]);
        }
    }
    args.add(["-vf", &filters(request)]);
    args.extend(&video_codec(&request.profile, request.encoder));
    args.add(["-pix_fmt", "yuv420p", "-colorspace", "bt709"]);
    args.add([
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
    ]);
    if request.profile.container == "mp4" && request.whole {
        args.add(["-movflags", "+faststart"]);
    }
    if let Some(streams) = request.streams {
        audio_codec(&mut args, streams, &request.profile);
    }
    args.path(output);
    args
}

/// Join the segments of `list` without encoding them again.
pub fn concat(
    list: &Path,
    streams: Option<&StreamInput>,
    profile: &Profile,
    output: &Path,
) -> Args {
    let mut args = Args::default();
    args.add(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
    args.add(["-f", "concat", "-safe", "0", "-i"]).path(list);
    match streams {
        Some(streams) => second_input(&mut args, streams),
        None => {
            args.add(["-map", "0:v:0", "-an"]);
        }
    }
    args.add(["-c:v", "copy"]);
    if profile.container == "mp4" {
        args.add(["-movflags", "+faststart"]);
    }
    if let Some(streams) = streams {
        audio_codec(&mut args, streams, profile);
    }
    args.path(output);
    args
}

/// One line of the list of `concat`.
pub fn concat_line(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    format!("file '{}'\n", text.replace('\'', "'\\''"))
}

pub fn rife(input: &Path, output: &Path, frames: u64, gpu: &str) -> Args {
    let mut args = Args::default();
    args.add(["-i"]).path(input).add(["-o"]).path(output);
    args.add(["-n", &frames.max(2).to_string(), "-f", "frame_%08d.png"]);
    // Only the v4 models accept a number of frames.
    args.add(["-m", "rife-v4.6"]);
    if !gpu.trim().is_empty() {
        args.add(["-g", gpu.trim()]);
    }
    args
}

/// The part of the video that was asked for, or none for all of it.
pub fn trim_range(start: Option<f64>, end: Option<f64>, duration: f64) -> Option<TimeRange> {
    let start = start.filter(|s| s.is_finite() && *s > 0.0);
    let end = end.filter(|e| e.is_finite() && *e > 0.0);
    if start.is_none() && end.is_none() {
        return None;
    }
    let limit = if duration > 0.0 {
        duration
    } else {
        f64::INFINITY
    };
    let from = start.unwrap_or(0.0).min(limit);
    let to = end.unwrap_or(limit).min(limit);
    // Without a duration and an end there is nothing to cut to.
    let to = if to.is_finite() { to } else { from + 1e7 };
    if to <= from || (from == 0.0 && (to - duration).abs() < 0.05) {
        return None;
    }
    Some(TimeRange {
        start: from,
        end: to,
    })
}

/// Whether the asked range holds nothing: better an error than the whole video.
pub fn is_empty_range(start: Option<f64>, end: Option<f64>, duration: f64) -> bool {
    let limit = if duration > 0.0 {
        duration
    } else {
        f64::INFINITY
    };
    end.unwrap_or(limit).min(limit) <= start.unwrap_or(0.0)
}

/// `name_upscayl_model_4x[_60xfps][_1s-5s].mp4`, `rate` being the factor of the
/// interpolation.
pub fn output_name(
    input: &Path,
    model: &str,
    size: &str,
    rate: u32,
    trim: Option<TimeRange>,
    container: &str,
) -> String {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let rate = if rate > 1 {
        format!("_{rate}xfps")
    } else {
        String::new()
    };
    let range = trim.map_or(String::new(), |t| {
        format!("_{}s-{}s", t.start.round(), t.end.round())
    });
    format!("{stem}_upscayl_{model}_{size}{rate}{range}.{container}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_trims_and_names() {
        let p = profile("h264", "webm", "high");
        assert_eq!((p.codec, p.container, p.quality), ("vp9", "webm", 0));
        assert_eq!(profile("vp9", "mp4", "x").container, "webm");
        assert_eq!(profile("vp9", "mkv", "x").container, "mkv");
        assert_eq!(scale_fps("30000/1001", 2), "60000/1001");
        assert_eq!(scale_fps("29.97", 2), "59.94");
        assert!(trim_range(None, None, 10.0).is_none());
        assert!(trim_range(Some(0.0), Some(9.99), 10.0).is_none());
        let t = trim_range(Some(2.0), Some(99.0), 10.0).unwrap();
        assert_eq!((t.start, t.end), (2.0, 10.0));
        // Would otherwise process everything.
        for (start, end) in [
            (11.0, None),
            (10.0, None),
            (5.0, Some(5.0)),
            (7.0, Some(3.0)),
        ] {
            assert!(is_empty_range(Some(start), end, 10.0), "{start} {end:?}");
        }
        assert!(!is_empty_range(None, None, 10.0));
        assert!(!is_empty_range(Some(5.0), Some(999.0), 10.0));
        assert!(!is_empty_range(Some(5.0), None, 0.0));
        let name = output_name(Path::new("a b.mov"), "m", "2x", 2, Some(t), "mp4");
        assert_eq!(name, "a b_upscayl_m_2x_2xfps_2s-10s.mp4");
        assert_eq!(
            concat_line(Path::new("C:\\a'b\\s.mp4")),
            "file 'C:/a'\\''b/s.mp4'\n"
        );
    }

    #[test]
    fn quality_tables_and_colour_filters() {
        let text = |codec: &str, quality, encoder: &str| {
            video_codec(&profile(codec, "mkv", quality), encoder).join(" ")
        };
        assert_eq!(
            text("h264", "balanced", "libx264"),
            "-c:v libx264 -preset fast -crf 18"
        );
        assert!(text("h265", "compact", "hevc_nvenc").contains("-cq 27 -b:v 0 -tag:v hvc1"));
        assert!(text("h264", "high", "h264_qsv").ends_with("-global_quality 17"));
        assert!(text("vp9", "balanced", "libvpx-vp9").contains("-crf 30"));
        let color = VideoSourceColor {
            matrix: "bt2020".into(),
            range: "tv".into(),
            transfer: Some("smpte2084".into()),
            ..Default::default()
        };
        let mapped = color_filters(&color, true, (4, 2)).join(",");
        assert!(mapped.starts_with("zscale=tin=smpte2084:min=2020_ncl:pin=2020:rin=limited"));
        assert!(mapped.ends_with("format=rgba"));
        let plain = color_filters(&color, false, (4, 2)).join(",");
        assert!(plain.starts_with("scale=4:2:in_color_matrix=bt2020:in_range=tv:"));
    }
}
