import { useEffect, useState } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { EstimateRequest, VideoMediaInfo } from "@common/types/types";
import { parseTimeInput } from "@common/video-upscayl-helpers";

/** Frames of the chosen range of a video. */
const frames = (
  info: VideoMediaInfo,
  trimStart: string,
  trimEnd: string,
): number => {
  const start = parseTimeInput(trimStart) ?? 0;
  const end = Math.min(
    parseTimeInput(trimEnd) ?? info.duration,
    info.duration,
  );
  const seconds = end - start;
  return info.duration > 0 && seconds > 0
    ? Math.round((info.estimatedFrames * seconds) / info.duration)
    : info.estimatedFrames;
};

/**
 * What to ask for the time of the video job: one request per video. Videos of a
 * batch are looked at here; `info` is the one that is loaded anyway.
 */
const useVideoEstimate = ({
  paths,
  info,
  trimStart,
  trimEnd,
  model,
  scale,
  tta,
  gpuId,
}: {
  paths: string[];
  info: VideoMediaInfo | null;
  trimStart: string;
  trimEnd: string;
  model: string;
  scale: string;
  tta: boolean;
  gpuId: string;
}): EstimateRequest[] => {
  const [looked, setLooked] = useState<Record<string, VideoMediaInfo>>({});
  const missing = info ? "" : JSON.stringify(paths.filter((p) => !looked[p]));

  useEffect(() => {
    if (!missing) return;
    let gone = false;
    (async () => {
      for (const path of JSON.parse(missing) as string[]) {
        const found: VideoMediaInfo | null = await window.electron
          .invoke(ELECTRON_COMMANDS.GET_VIDEO_INFO, path)
          .catch(() => null);
        if (gone) return;
        if (found) setLooked((all) => ({ ...all, [path]: found }));
      }
    })();
    return () => {
      gone = true;
    };
  }, [missing]);

  const infos = info ? [info] : paths.map((path) => looked[path]);
  // A part of a batch would be a wrong total.
  if (paths.length === 0 || infos.some((i) => !i?.estimatedFrames)) return [];
  return infos.map((video) => ({
    kind: "video" as const,
    width: video.width,
    height: video.height,
    count: frames(video, trimStart, trimEnd),
    model,
    scale,
    double: false,
    tta,
    gpuId: gpuId || null,
  }));
};

export default useVideoEstimate;
