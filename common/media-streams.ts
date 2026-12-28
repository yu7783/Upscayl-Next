/** What the original file contains besides the picture. */
export type SourceStreams = {
  /** Codec of every audio track, null when FFmpeg does not know it. */
  audio: Array<string | null>;
  subtitles: Array<string | null>;
  /** Fonts for subtitles, only found in MKV files. */
  attachments: number;
};
