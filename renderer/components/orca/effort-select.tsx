import { useAtom } from "jotai";
import { effortAtom } from "@/atoms/user-settings-atom";
import { EFFORT_NAMES, EFFORTS } from "@common/orca";
import useTranslation from "../hooks/use-translation";

const HELP = {
  low: "LOW_HELP",
  medium: "MEDIUM_HELP",
  high: "HIGH_HELP",
  xhigh: "XHIGH_HELP",
} as const;

/** How much work "Automatic" puts into a picture. */
const EffortSelect = ({ disabled }: { disabled: boolean }) => {
  const t = useTranslation();
  const [effort, setEffort] = useAtom(effortAtom);
  return (
    <fieldset className="flex flex-col gap-1.5 text-xs" disabled={disabled}>
      <legend className="mb-1 text-sm">{t("EFFORT.TITLE")}</legend>
      <div className="join">
        {EFFORTS.map((value) => (
          <input
            key={value}
            type="radio"
            name="effort"
            className="btn join-item btn-sm flex-1"
            aria-label={EFFORT_NAMES[value]}
            aria-describedby="effort-help"
            checked={effort === value}
            onChange={() => setEffort(value)}
          />
        ))}
      </div>
      <p id="effort-help" role="status" className="text-base-content/70">
        {t(`EFFORT.${HELP[effort]}`)}
      </p>
    </fieldset>
  );
};

export default EffortSelect;
