//! Which audio, subtitle and attachment streams of the original go into the
//! result (`common/media-streams.ts` of version 2).

use crate::types::SourceStreams;

pub struct Request<'a> {
    pub source: &'a SourceStreams,
    pub container: &'a str,
    pub keep_audio: bool,
    /// The result starts later than the original: audio is encoded again to be
    /// cut exactly, and subtitles are moved.
    pub starts_later: bool,
    /// Encoder and bit rate for audio that cannot be copied.
    pub audio: (&'a str, &'a str),
    /// Number of the input that the original is.
    pub input: u32,
}

const PICTURES: [&str; 3] = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"];
const TEXTS: [&str; 7] = ["subrip", "srt", "ass", "ssa", "webvtt", "mov_text", "text"];

fn copies(container: &str, codec: &str) -> bool {
    let list: &[&str] = match container {
        "mp4" => &["aac", "mp3", "ac3", "eac3", "alac"],
        "webm" => &["opus", "vorbis"],
        _ => &[
            "aac",
            "mp2",
            "mp3",
            "ac3",
            "eac3",
            "dts",
            "truehd",
            "flac",
            "alac",
            "opus",
            "vorbis",
            "wavpack",
            "tta",
            "pcm_s16le",
            "pcm_s24le",
            "pcm_s32le",
            "pcm_f32le",
        ],
    };
    list.contains(&codec)
}

/// The codec of a subtitle in the container, none when it cannot be stored.
fn subtitle(container: &str, codec: &str) -> Option<&'static str> {
    if PICTURES.contains(&codec) {
        return (container == "mkv").then_some("copy");
    }
    if !TEXTS.contains(&codec) {
        return None;
    }
    Some(match container {
        "mp4" if codec == "mov_text" => "copy",
        "mp4" => "mov_text",
        "webm" if codec == "webvtt" => "copy",
        "webm" => "webvtt",
        _ if codec == "mov_text" || codec == "text" => "srt",
        _ => "copy",
    })
}

pub fn loses_subtitles(source: &SourceStreams, container: &str) -> bool {
    source
        .subtitles
        .iter()
        .any(|codec| subtitle(container, codec.as_deref().unwrap_or("")).is_none())
}

/// The maps and codecs for the output.
pub fn build(request: &Request) -> Vec<String> {
    let input = request.input;
    let mut maps: Vec<String> = Vec::new();
    let mut codecs: Vec<String> = Vec::new();
    let add = |list: &mut Vec<String>, items: &[String]| list.extend_from_slice(items);
    if request.keep_audio {
        let mut out = 0;
        for (index, codec) in request.source.audio.iter().enumerate() {
            let Some(codec) = codec else { continue };
            add(&mut maps, &["-map".into(), format!("{input}:a:{index}")]);
            if !request.starts_later && copies(request.container, codec) {
                add(&mut codecs, &[format!("-c:a:{out}"), "copy".into()]);
            } else {
                let (encoder, rate) = request.audio;
                add(&mut codecs, &[format!("-c:a:{out}"), encoder.into()]);
                add(&mut codecs, &[format!("-b:a:{out}"), rate.into()]);
            }
            out += 1;
        }
    }
    let mut subtitles = 0;
    for (index, codec) in request.source.subtitles.iter().enumerate() {
        let codec = codec.as_deref().unwrap_or("");
        let Some(target) = subtitle(request.container, codec) else {
            continue;
        };
        add(&mut maps, &["-map".into(), format!("{input}:s:{index}")]);
        add(&mut codecs, &[format!("-c:s:{subtitles}"), target.into()]);
        subtitles += 1;
    }
    if subtitles > 0 && request.starts_later {
        // A line that is on screen at the cut would start below zero and move
        // the whole output.
        let shift =
            "setts=pts=max(PTS\\,0):dts=max(DTS\\,0):duration=max(DURATION+min(PTS\\,0)\\,1)";
        add(&mut codecs, &["-bsf:s".into(), shift.into()]);
    }
    if request.container == "mkv" && request.source.attachments > 0 && subtitles > 0 {
        add(&mut maps, &["-map".into(), format!("{input}:t?")]);
        add(&mut codecs, &["-c:t".into(), "copy".into()]);
    }
    for option in ["-map_metadata", "-map_chapters"] {
        add(&mut maps, &[option.into(), input.to_string()]);
    }
    maps.extend(codecs);
    maps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_are_copied_converted_or_left_out() {
        let source = SourceStreams {
            audio: vec![Some("aac".into()), None, Some("opus".into())],
            subtitles: vec![Some("subrip".into()), Some("dvd_subtitle".into())],
            attachments: 1,
        };
        let request = |container, starts_later| Request {
            source: &source,
            container,
            keep_audio: true,
            starts_later,
            audio: ("aac", "192k"),
            input: 1,
        };
        let mp4 = build(&request("mp4", false)).join(" ");
        assert_eq!(
            mp4,
            "-map 1:a:0 -map 1:a:2 -map 1:s:0 -map_metadata 1 -map_chapters 1 \
             -c:a:0 copy -c:a:1 aac -b:a:1 192k -c:s:0 mov_text"
        );
        assert!(loses_subtitles(&source, "mp4") && !loses_subtitles(&source, "mkv"));
        let mkv = build(&request("mkv", true)).join(" ");
        assert!(mkv.contains("-map 1:t?") && mkv.contains("-c:s:1 copy"));
        assert!(mkv.contains("-c:a:0 aac") && mkv.contains("-bsf:s setts="));
    }
}
