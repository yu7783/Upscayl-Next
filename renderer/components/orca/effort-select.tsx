import { useAtom } from "jotai";
import { effortAtom } from "@/atoms/user-settings-atom";
import { EFFORT_LEVELS } from "@common/orca";
import useTranslation from "../hooks/use-translation";

const KEYS = { low: "LOW", medium: "MEDIUM" } as const;

/** How much work "Automatic" may do for a picture. */
const EffortSelect = ({ disabled }: { disabled: boolean }) => {
  const t = useTranslation();
  const [effort, setEffort] = useAtom(effortAtom);
  return (
    <fieldset
      className="mt-2 flex flex-col gap-1.5 text-xs"
      disabled={disabled}
      aria-describedby="effort-help"
    >
      <legend className="mb-1 text-base-content/80">{t("EFFORT.TITLE")}</legend>
      <div className="flex flex-wrap gap-x-4 gap-y-1.5">
        {EFFORT_LEVELS.map((level) => (
          <label key={level} className="flex cursor-pointer items-center gap-2">
            <input
              type="radio"
              name="effort"
              className="radio-primary radio radio-xs"
              checked={effort === level}
              onChange={() => setEffort(level)}
            />
            <span className="font-medium">{t(`EFFORT.${KEYS[level]}`)}</span>
          </label>
        ))}
      </div>
      <p id="effort-help" className="text-base-content/60">
        {t(`EFFORT.${KEYS[effort]}_HELP`)}
      </p>
    </fieldset>
  );
};

export default EffortSelect;
