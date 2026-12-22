import type { VideoContainerFormat } from "./types/types";

/** What the original file contains besides the picture. */
export type SourceStreams = {
  /** Codec of every audio track, null when FFmpeg does not know it. */
  audio: Array<string | null>;
  subtitles: Array<string | null>;
  /** Fonts for subtitles, only found in MKV files. */
  attachments: number;
};

const COPY_AUDIO: Record<VideoContainerFormat, readonly string[]> = {
  mp4: ["aac", "mp3", "ac3", "eac3", "alac"],
  mkv: [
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
  webm: ["opus", "vorbis"],
};

const TEXT_SUBTITLES = [
  "subrip",
  "srt",
  "ass",
  "ssa",
  "webvtt",
  "mov_text",
  "text",
];
const PICTURE_SUBTITLES = [
  "hdmv_pgs_subtitle",
  "dvd_subtitle",
  "dvb_subtitle",
];

/** Codec to write for one subtitle track, or null if it cannot be stored. */
const subtitleCodec = (
  codec: string | null,
  container: VideoContainerFormat,
): string | null => {
  if (codec === null) return null;
  if (PICTURE_SUBTITLES.includes(codec)) {
    return container === "mkv" ? "copy" : null;
  }
  if (!TEXT_SUBTITLES.includes(codec)) return null;
  if (container === "mp4") return codec === "mov_text" ? "copy" : "mov_text";
  if (container === "webm") return codec === "webvtt" ? "copy" : "webvtt";
  return codec === "mov_text" || codec === "text" ? "srt" : "copy";
};

export function parseSourceStreams(streams: any[]): SourceStreams {
  const codecs = (type: string) =>
    streams
      .filter((stream) => stream.codec_type === type)
      .map((stream) => stream.codec_name ?? null);
  return {
    audio: codecs("audio"),
    subtitles: codecs("subtitle"),
    attachments: codecs("attachment").length,
  };
}

/** True when a subtitle track of the original cannot be kept in `container`. */
export function losesSubtitles(
  source: SourceStreams,
  container: VideoContainerFormat,
): boolean {
  return source.subtitles.some((codec) => !subtitleCodec(codec, container));
}

/**
 * FFmpeg arguments that take sound, subtitles, fonts, chapters and tags over
 * from input `inputIndex`. Sound that the container supports is copied without
 * any loss, everything else is converted.
 */
export function buildSourceStreamArgs({
  source,
  container,
  keepAudio,
  startsLater,
  audioEncoder,
  audioBitrate,
  inputIndex = 1,
}: {
  source: SourceStreams;
  container: VideoContainerFormat;
  keepAudio: boolean;
  /** The result starts in the middle of the original. */
  startsLater: boolean;
  audioEncoder: string;
  audioBitrate: string;
  inputIndex?: number;
}): string[] {
  const maps: string[] = [];
  const codecs: string[] = [];
  let audioCount = 0;
  if (keepAudio) {
    source.audio.forEach((codec, index) => {
      if (codec === null) return;
      maps.push("-map", `${inputIndex}:a:${index}`);
      // Copied sound can only be cut between packets. Encoding it again cuts
      // exactly, which keeps it in sync with the first frame.
      if (!startsLater && COPY_AUDIO[container].includes(codec)) {
        codecs.push(`-c:a:${audioCount}`, "copy");
      } else {
        codecs.push(`-c:a:${audioCount}`, audioEncoder);
        codecs.push(`-b:a:${audioCount}`, audioBitrate);
      }
      audioCount += 1;
    });
  }
  let subtitleCount = 0;
  source.subtitles.forEach((codec, index) => {
    const target = subtitleCodec(codec, container);
    if (!target) return;
    maps.push("-map", `${inputIndex}:s:${index}`);
    codecs.push(`-c:s:${subtitleCount}`, target);
    subtitleCount += 1;
  });
  if (startsLater && subtitleCount > 0) {
    // A line already on screen at the start would begin before zero, and the
    // whole result would be shifted by that time. Shorten the line instead.
    codecs.push(
      "-bsf:s",
      "setts=pts=max(PTS\\,0):dts=max(DTS\\,0):duration=max(DURATION+min(PTS\\,0)\\,1)",
    );
  }
  if (container === "mkv" && source.attachments > 0 && subtitleCount > 0) {
    maps.push("-map", `${inputIndex}:t?`);
    codecs.push("-c:t", "copy");
  }
  return [
    ...maps,
    "-map_metadata",
    String(inputIndex),
    "-map_chapters",
    String(inputIndex),
    ...codecs,
  ];
}
