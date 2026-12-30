import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useAtomValue } from "jotai";
import {
  customWidthAtom,
  doubleUpscaylAtom,
  effortAtom,
  gpuIdAtom,
  saveImageAsAtom,
  scaleAtom,
  selectedModelIdAtom,
  tileSizeAtom,
  ttaModeAtom,
  useCustomWidthAtom,
} from "@/atoms/user-settings-atom";
import { localFileUrl } from "@/lib/local-file-url";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { PreviewRect, PreviewRequest, PreviewResult } from "@common/types/types";
import useModelName from "../hooks/use-model-name";
import useTranslation from "../hooks/use-translation";
import Spinner from "../icons/spinner-svg";

/** The longest side the app computes, see preview.rs. */
const MAX_SIDE = 640;
const MAX_SIDE_DOUBLE = 256;
const MAX_ZOOM = 8;

let lastToken = 0;
/** Larger than every token before, also after the page was loaded again. */
const nextToken = () => (lastToken = Math.max(Date.now(), lastToken + 1));

type View = { zoom: number; x: number; y: number };

/**
 * The picture with the model applied to the part that can be seen. Drag or use
 * the arrow keys to move, the wheel or + and - to zoom.
 */
const LivePreview = ({
  imagePath,
  setDimensions,
}: {
  imagePath: string;
  setDimensions: (dimensions: { width: number; height: number }) => void;
}) => {
  const t = useTranslation();
  const modelName = useModelName();
  const model = useAtomValue(selectedModelIdAtom);
  const effort = useAtomValue(effortAtom);
  const scale = useAtomValue(scaleAtom);
  const useCustomWidth = useAtomValue(useCustomWidthAtom);
  const customWidth = useAtomValue(customWidthAtom);
  const double = useAtomValue(doubleUpscaylAtom);
  const tileSize = useAtomValue(tileSizeAtom);
  const ttaMode = useAtomValue(ttaModeAtom);
  const gpuId = useAtomValue(gpuIdAtom);
  const saveImageAs = useAtomValue(saveImageAsAtom);
  // A custom width is applied to the whole picture; show the model as it is.
  const shownScale = useCustomWidth && customWidth > 0 ? "" : scale;

  const frame = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [natural, setNatural] = useState({ path: "", width: 0, height: 0 });
  const [view, setView] = useState<View | null>(null);
  const [result, setResult] = useState<PreviewResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [original, setOriginal] = useState(false);
  const drag = useRef<{ x: number; y: number } | null>(null);
  const ready = natural.path === imagePath && natural.width > 0;

  useLayoutEffect(() => {
    const element = frame.current;
    if (!element) return;
    const measure = () =>
      setSize({ width: element.clientWidth, height: element.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const fit =
    ready && size.width > 0
      ? Math.min(size.width / natural.width, size.height / natural.height)
      : 1;
  const side = double ? MAX_SIDE_DOUBLE : MAX_SIDE;
  // Close enough that all that can be seen is computed.
  const start = Math.max(fit, size.width / side, size.height / side);
  const zoom = view?.zoom ?? start;
  const center = view ?? { x: natural.width / 2, y: natural.height / 2 };

  /** Keep the picture in the frame. */
  const clamp = useCallback(
    (next: View): View => {
      const axis = (at: number, shown: number, all: number) =>
        shown >= all
          ? all / 2
          : Math.min(Math.max(at, shown / 2), all - shown / 2);
      const zoom = Math.min(Math.max(next.zoom, fit), Math.max(MAX_ZOOM, fit));
      return {
        zoom,
        x: axis(next.x, size.width / zoom, natural.width),
        y: axis(next.y, size.height / zoom, natural.height),
      };
    },
    [fit, size.width, size.height, natural.width, natural.height],
  );
  const shown = clamp({ zoom, x: center.x, y: center.y });
  const left = size.width / 2 - shown.x * shown.zoom;
  const top = size.height / 2 - shown.y * shown.zoom;

  const move = (dx: number, dy: number) =>
    setView(clamp({ ...shown, x: shown.x + dx, y: shown.y + dy }));
  const zoomBy = (factor: number) =>
    setView(clamp({ ...shown, zoom: shown.zoom * factor }));

  // The visible part in pixels of the picture.
  let rect: PreviewRect | null = null;
  if (ready && size.width > 0) {
    const x = Math.max(0, Math.floor(-left / shown.zoom));
    const y = Math.max(0, Math.floor(-top / shown.zoom));
    const right = Math.min(
      natural.width,
      Math.ceil((size.width - left) / shown.zoom),
    );
    const bottom = Math.min(
      natural.height,
      Math.ceil((size.height - top) / shown.zoom),
    );
    rect = { x, y, width: right - x, height: bottom - y };
  }
  const request = rect && {
    imagePath,
    rect,
    model,
    effort,
    scale: shownScale,
    tileSize,
    ttaMode,
    gpuId: gpuId.length === 0 ? null : gpuId,
    saveImageAs,
    double,
  };
  const asked = JSON.stringify(request);
  const latest = useRef(0);

  useEffect(() => {
    const request: Omit<PreviewRequest, "token"> | null = JSON.parse(asked);
    if (!request) return;
    setBusy(true);
    const timer = setTimeout(async () => {
      const token = nextToken();
      latest.current = token;
      try {
        const answer: PreviewResult | null = await window.electron.invoke(
          ELECTRON_COMMANDS.PREVIEW_REGION,
          { ...request, token },
        );
        if (latest.current !== token) return;
        if (answer) {
          setResult(answer);
          setError("");
        }
        setBusy(false);
      } catch (failure) {
        if (latest.current !== token) return;
        setError(String((failure as Error)?.message ?? failure));
        setResult(null);
        setBusy(false);
      }
    }, 300);
    return () => clearTimeout(timer);
  }, [asked]);

  // What was made with other settings must not pass for the new ones.
  const settings = JSON.stringify([
    imagePath,
    model,
    effort,
    shownScale,
    ttaMode,
    double,
    saveImageAs,
  ]);
  useEffect(() => setResult(null), [settings]);
  useEffect(() => setView(null), [imagePath]);

  // Leaving stops the work.
  useEffect(
    () => () => {
      latest.current = nextToken();
      window.electron
        .invoke(ELECTRON_COMMANDS.PREVIEW_REGION, {
          token: latest.current,
          imagePath: "",
        })
        .catch(() => {});
    },
    [],
  );

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.target !== event.currentTarget) return;
    const step = 80 / shown.zoom;
    const actions: Record<string, () => void> = {
      ArrowLeft: () => move(-step, 0),
      ArrowRight: () => move(step, 0),
      ArrowUp: () => move(0, -step),
      ArrowDown: () => move(0, step),
      "+": () => zoomBy(1.25),
      "=": () => zoomBy(1.25),
      "-": () => zoomBy(0.8),
      "0": () => setView(clamp({ ...shown, zoom: fit })),
    };
    const action = actions[event.key];
    if (!action) return;
    event.preventDefault();
    action();
  };

  const place = (part: PreviewRect): React.CSSProperties => ({
    left: left + part.x * shown.zoom,
    top: top + part.y * shown.zoom,
    width: part.width * shown.zoom,
    height: part.height * shown.zoom,
  });

  return (
    <div
      className="relative h-full w-full bg-gradient-to-br from-base-300 to-base-100"
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <div
        ref={frame}
        tabIndex={0}
        role="application"
        aria-label={t("PREVIEW.LABEL")}
        aria-describedby="live-preview-hint"
        className="relative h-full w-full cursor-grab touch-none overflow-hidden focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary active:cursor-grabbing"
        onKeyDown={onKeyDown}
        onWheel={(event) => zoomBy(event.deltaY < 0 ? 1.15 : 1 / 1.15)}
        onPointerDown={(event) => {
          drag.current = { x: event.clientX, y: event.clientY };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          if (!drag.current) return;
          move(
            (drag.current.x - event.clientX) / shown.zoom,
            (drag.current.y - event.clientY) / shown.zoom,
          );
          drag.current = { x: event.clientX, y: event.clientY };
        }}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
      >
        <img
          key={imagePath}
          src={localFileUrl(imagePath)}
          alt=""
          draggable={false}
          onLoad={(event) => {
            const { naturalWidth: width, naturalHeight: height } =
              event.currentTarget;
            setNatural({ path: imagePath, width, height });
            setDimensions({ width, height });
          }}
          className="absolute max-w-none select-none"
          style={
            ready
              ? place({ x: 0, y: 0, ...natural })
              : { visibility: "hidden" }
          }
        />
        {result && !original && ready && (
          <img
            src={localFileUrl(result.path)}
            alt={t("PREVIEW.RESULT_ALT")}
            draggable={false}
            className="pointer-events-none absolute max-w-none select-none outline outline-1 outline-primary"
            style={place(result.rect)}
          />
        )}
      </div>

      {/* Below the switch at the top. */}
      <div className="pointer-events-none absolute inset-x-0 bottom-0 flex flex-col items-center gap-2 p-2">
        <div role="status" aria-live="polite" className="flex justify-center">
          {busy ? (
            <span className="flex items-center gap-2 rounded-btn bg-base-100 px-3 py-1 text-xs shadow">
              <Spinner className="h-3 w-3 animate-spin" />
              {t("PREVIEW.WORKING")}
            </span>
          ) : error ? (
            <span className="max-w-md rounded-btn bg-base-100 px-3 py-1 text-center text-xs text-error shadow">
              {error.includes("PREVIEW_UNSUPPORTED")
                ? t("PREVIEW.TOO_SLOW")
                : t("PREVIEW.FAILED", { error })}
            </span>
          ) : result ? (
            <span className="rounded-btn bg-base-100 px-3 py-1 text-xs shadow">
              {modelName(result.model)}
            </span>
          ) : null}
        </div>
        <div className="pointer-events-auto flex flex-wrap items-center justify-center gap-1 rounded-btn bg-base-100 p-1 shadow">
          <button
            type="button"
            className="btn btn-square btn-ghost btn-xs"
            aria-label={t("PREVIEW.ZOOM_OUT")}
            title={t("PREVIEW.ZOOM_OUT")}
            onClick={() => zoomBy(0.8)}
          >
            −
          </button>
          <span className="w-12 text-center text-xs tabular-nums">
            {Math.round(shown.zoom * 100)}%
          </span>
          <button
            type="button"
            className="btn btn-square btn-ghost btn-xs"
            aria-label={t("PREVIEW.ZOOM_IN")}
            title={t("PREVIEW.ZOOM_IN")}
            onClick={() => zoomBy(1.25)}
          >
            +
          </button>
          <button
            type="button"
            className={`btn btn-xs ${original ? "btn-primary" : "btn-ghost"}`}
            aria-pressed={original}
            onClick={() => setOriginal((value) => !value)}
          >
            {t("PREVIEW.ORIGINAL")}
          </button>
        </div>
        <p
          id="live-preview-hint"
          className="hidden max-w-md rounded-btn bg-base-100 px-2 py-1 text-center text-xs text-base-content/70 md:block"
        >
          {t("PREVIEW.HINT")}
        </p>
      </div>
    </div>
  );
};

export default LivePreview;
