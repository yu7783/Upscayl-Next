import { useAtom } from "jotai";
import { effortAtom, videoEffortAtom } from "@/atoms/user-settings-atom";
import {
  DEFAULT_EFFORT,
  Effort,
  EFFORT_LEVELS,
  VIDEO_EFFORT_LEVELS,
} from "@common/orca";
import useTranslation from "../hooks/use-translation";
import { EFFORT_KEYS } from "../hooks/use-model-name";

/** How much work "Auto" may do, for pictures or for videos. */
const EffortSelect = ({
  disabled,
  video = false,
  keptGif = false,
}: {
  disabled: boolean;
  video?: boolean;
  /** Only GIFs that stay GIFs are chosen: they are upscaled as medium. */
  keptGif?: boolean;
}) => {
  const t = useTranslation();
  const [chosen, setEffort] = useAtom(video ? videoEffortAtom : effortAtom);
  const effort = keptGif ? DEFAULT_EFFORT : chosen;
  const off = disabled || keptGif;
  const name = video ? "video-effort" : "effort";
  const levels: readonly Effort[] = video ? VIDEO_EFFORT_LEVELS : EFFORT_LEVELS;
  // XHigh only cautions: much more time for little gain. A kept GIF says why
  // the levels are off, in place of what medium does.
  const caution = effort === "xhigh";
  const help = keptGif
    ? "KEPT_GIF"
    : caution
      ? "XHIGH_CAUTION"
      : `${video ? "VIDEO_" : ""}${EFFORT_KEYS[effort]}_HELP`;
  return (
    <fieldset
      className="mt-2 flex flex-col gap-1.5 text-xs"
      disabled={off}
      aria-describedby={`${name}-help`}
    >
      <legend className="mb-1 text-base-content/80">{t("EFFORT.TITLE")}</legend>
      {/* Four do not fit in one row in every language: two rows of two. */}
      <div
        className={
          video
            ? "flex flex-wrap gap-x-3 gap-y-1.5"
            : "grid grid-cols-2 gap-1.5"
        }
      >
        {levels.map((level) => (
          <label key={level} className="flex cursor-pointer items-center gap-2">
            <input
              type="radio"
              name={name}
              value={level}
              className="radio-primary radio radio-xs disabled:checked:opacity-70"
              checked={effort === level}
              onChange={() => setEffort(level)}
            />
            {/* While off, the chosen level stays readable and stands out. */}
            <span
              className={
                !off
                  ? "font-medium"
                  : effort === level
                    ? "font-bold"
                    : "font-medium opacity-50"
              }
            >
              {t(`EFFORT.${EFFORT_KEYS[level]}`)}
            </span>
          </label>
        ))}
      </div>
      <p
        id={`${name}-help`}
        className={
          caution
            ? "rounded-box border border-warning bg-warning/10 px-3 py-2 text-base-content"
            : "text-base-content/60"
        }
      >
        {t(`EFFORT.${help}` as any)}
      </p>
    </fieldset>
  );
};

export default EffortSelect;
