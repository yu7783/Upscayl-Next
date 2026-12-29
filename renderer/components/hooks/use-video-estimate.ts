import { useEffect, useState } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import {
  EstimateRequest,
  MediaAnalysis,
  VideoMediaInfo,
} from "@common/types/types";
import { parseTimeInput } from "@common/video-upscayl-helpers";
import { Effort, effortMixes, ORCA_AUTO_ID } from "@common/orca";
import { analyze } from "./use-analysis";
import { effortFor } from "@common/gif-helpers";

/** Frames of the chosen range of a video. */
const frames = (
  info: VideoMediaInfo,
  trimStart: string,
  trimEnd: string,
): number => {
  const start = parseTimeInput(trimStart) ?? 0;
  const end = Math.min(parseTimeInput(trimEnd) ?? info.duration, info.duration);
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
  effort,
  keepGif,
}: {
  paths: string[];
  info: VideoMediaInfo | null;
  trimStart: string;
  trimEnd: string;
  model: string;
  scale: string;
  tta: boolean;
  gpuId: string;
  effort: Effort;
  keepGif: boolean;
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

  // A mixture depends on what the videos show. A failed look counts too: the
  // app then takes the content as unknown.
  const mixes = model === ORCA_AUTO_ID && effortMixes(effort);
  const wanted = mixes ? JSON.stringify([effort, paths, keepGif]) : "";
  const [shares, setShares] = useState<{
    wanted: string;
    of: MediaAnalysis["shares"][];
  }>({ wanted: "", of: [] });
  useEffect(() => {
    if (!wanted) return;
    let gone = false;
    const [effort, paths, keepGif] = JSON.parse(wanted) as [
      Effort,
      string[],
      boolean,
    ];
    (async () => {
      const of: MediaAnalysis["shares"][] = [];
      for (const path of paths) {
        of.push(
          (await analyze(path, effortFor(path, keepGif, effort)))?.shares,
        );
        if (gone) return;
      }
      setShares({ wanted, of });
    })();
    return () => {
      gone = true;
    };
  }, [wanted]);

  const infos = info ? [info] : paths.map((path) => looked[path]);
  // A part of a batch would be a wrong total.
  if (paths.length === 0 || infos.some((i) => !i?.estimatedFrames)) return [];
  if (mixes && shares.wanted !== wanted) return [];
  return infos.map((video, index) => ({
    kind: "video" as const,
    width: video.width,
    height: video.height,
    count: frames(video, trimStart, trimEnd),
    model,
    scale,
    double: false,
    tta,
    gpuId: gpuId || null,
    ...(mixes
      ? {
          effort: effortFor(paths[index], keepGif, effort),
          shares: shares.of[index],
        }
      : {}),
  }));
};

export default useVideoEstimate;
