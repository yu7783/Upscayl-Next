import { useEffect, useState } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { DEFAULT_EFFORT, Effort } from "@common/orca";
import { MediaAnalysis } from "@common/types/types";

const known = new Map<string, Promise<MediaAnalysis | null>>();

/**
 * What a file, or the pictures of a folder, show. Null while unknown. The
 * suggested model depends on the effort, so each effort is asked for itself.
 */
export const analyze = (
  path: string,
  effort: Effort = DEFAULT_EFFORT,
): Promise<MediaAnalysis | null> => {
  const key = JSON.stringify([path, effort]);
  let answer = known.get(key);
  if (!answer) {
    answer = window.electron
      .invoke(ELECTRON_COMMANDS.ANALYZE_MEDIA, { path, effort })
      .catch(() => {
        // Another try later: the file or FFmpeg may be there then.
        known.delete(key);
        return null;
      });
    known.set(key, answer);
    if (known.size > 20) known.delete(known.keys().next().value);
  }
  return answer;
};

const useAnalysis = (path: string, effort: Effort = DEFAULT_EFFORT) => {
  const [result, setResult] = useState<{
    path: string;
    effort: Effort;
    analysis: MediaAnalysis | null;
  }>({ path: "", effort, analysis: null });
  useEffect(() => {
    if (!path) return;
    let gone = false;
    analyze(path, effort).then(
      (analysis) => !gone && setResult({ path, effort, analysis }),
    );
    return () => {
      gone = true;
    };
  }, [path, effort]);
  return result.path === path && result.effort === effort
    ? result.analysis
    : null;
};

export default useAnalysis;
