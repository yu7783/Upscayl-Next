import { useEffect, useState } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { MediaAnalysis } from "@common/types/types";

const known = new Map<string, Promise<MediaAnalysis | null>>();

/** What a file, or the pictures of a folder, show. Null while unknown. */
export const analyze = (path: string): Promise<MediaAnalysis | null> => {
  let answer = known.get(path);
  if (!answer) {
    answer = window.electron
      .invoke(ELECTRON_COMMANDS.ANALYZE_MEDIA, { path })
      .catch(() => {
        // Another try later: the file or FFmpeg may be there then.
        known.delete(path);
        return null;
      });
    known.set(path, answer);
    if (known.size > 20) known.delete(known.keys().next().value);
  }
  return answer;
};

const useAnalysis = (path: string) => {
  const [result, setResult] = useState<{
    path: string;
    analysis: MediaAnalysis | null;
  }>({ path: "", analysis: null });
  useEffect(() => {
    if (!path) return;
    let gone = false;
    analyze(path).then((analysis) => !gone && setResult({ path, analysis }));
    return () => {
      gone = true;
    };
  }, [path]);
  return result.path === path ? result.analysis : null;
};

export default useAnalysis;
