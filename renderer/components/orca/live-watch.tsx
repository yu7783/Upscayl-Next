import { useEffect, useRef, useState } from "react";
import { useAtomValue } from "jotai";
import {
  videoSegmentsAtom,
  videoWatchSourceAtom,
} from "@/atoms/user-settings-atom";
import { localFileUrl } from "@/lib/local-file-url";
import useTranslation from "../hooks/use-translation";

/**
 * The finished parts of a running video job, one after the other, next to the
 * same moment of the source.
 */
const LiveWatch = () => {
  const t = useTranslation();
  const segments = useAtomValue(videoSegmentsAtom);
  const watched = useAtomValue(videoWatchSourceAtom);
  const [at, setAt] = useState(0);
  const [ended, setEnded] = useState(false);
  const [broken, setBroken] = useState(false);
  const source = useRef<HTMLVideoElement>(null);
  const result = useRef<HTMLVideoElement>(null);
  const segment = segments[Math.min(at, segments.length - 1)];

  // The part that was waited for has arrived.
  useEffect(() => {
    if (ended && at < segments.length - 1) {
      setEnded(false);
      setAt(at + 1);
    }
  }, [ended, at, segments.length]);

  const follow = () => {
    if (!source.current || !result.current) return;
    const time =
      watched.offset + segment.startSeconds + result.current.currentTime;
    if (Math.abs(source.current.currentTime - time) > 0.2) {
      source.current.currentTime = time;
    }
  };

  if (!segment) return null;
  if (!segment.playable || broken) {
    return (
      <p role="status" className="max-w-md text-center text-sm">
        {t("WATCH.UNPLAYABLE")}
      </p>
    );
  }
  return (
    <section
      aria-label={t("WATCH.TITLE")}
      className="flex min-h-0 w-full flex-1 flex-col gap-2"
    >
      <div className="grid min-h-0 flex-1 grid-cols-1 grid-rows-2 gap-2 lg:grid-cols-2 lg:grid-rows-1">
        {watched.path && (
          <figure className="flex min-h-0 flex-col overflow-hidden rounded-box border border-base-content/10 bg-black">
            <figcaption className="bg-base-100 px-3 py-1 text-xs font-semibold">
              {t("WATCH.SOURCE")}
            </figcaption>
            <video
              ref={source}
              src={localFileUrl(watched.path)}
              muted
              playsInline
              onLoadedMetadata={follow}
              className="min-h-0 w-full flex-1 object-contain"
            />
          </figure>
        )}
        <figure className="flex min-h-0 flex-col overflow-hidden rounded-box border border-primary/40 bg-black">
          <figcaption className="flex justify-between gap-2 bg-base-100 px-3 py-1 text-xs font-semibold text-primary">
            <span>{t("WATCH.UPSCALED")}</span>
            <span className="font-normal text-base-content/70">
              {t("WATCH.PART", { number: String(segment.index) })}
            </span>
          </figcaption>
          <video
            ref={result}
            src={localFileUrl(segment.path)}
            muted
            autoPlay
            controls
            playsInline
            onPlay={() => {
              setEnded(false);
              follow();
              source.current?.play().catch(() => {});
            }}
            onPause={() => source.current?.pause()}
            onTimeUpdate={follow}
            onEnded={() => {
              if (at < segments.length - 1) setAt(at + 1);
              else setEnded(true);
            }}
            onError={() => setBroken(true)}
            className="min-h-0 w-full flex-1 object-contain"
          />
        </figure>
      </div>
      <div className="flex items-center justify-center gap-2 text-xs">
        <button
          type="button"
          className="btn btn-ghost btn-xs"
          onClick={() => {
            setEnded(false);
            setAt(0);
            if (result.current) result.current.currentTime = 0;
            result.current?.play().catch(() => {});
          }}
        >
          {t("WATCH.AGAIN")}
        </button>
        <span role="status">{ended ? t("WATCH.WAITING") : ""}</span>
      </div>
    </section>
  );
};

export default LiveWatch;
