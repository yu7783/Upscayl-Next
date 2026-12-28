import { useAtom } from "jotai";
import { videoDifferentialAtom } from "@/atoms/user-settings-atom";
import useTranslation from "../hooks/use-translation";

const CHOICES = [
  { value: "off", key: "OFF", help: "OFF_HELP" },
  { value: "exact", key: "EXACT", help: "EXACT_HELP" },
  { value: "noise", key: "NOISE", help: "NOISE_HELP" },
] as const;

/** How much of the frame before a video job may take over. */
const DifferentialSelect = ({ disabled }: { disabled: boolean }) => {
  const t = useTranslation();
  const [differential, setDifferential] = useAtom(videoDifferentialAtom);
  return (
    <fieldset className="flex flex-col gap-1.5 text-xs" disabled={disabled}>
      <legend className="mb-1 text-base-content/80">
        {t("DIFFERENTIAL.TITLE")}
      </legend>
      {CHOICES.map(({ value, key, help }) => (
        <label key={value} className="flex cursor-pointer items-start gap-2">
          <input
            type="radio"
            name="differential"
            className="radio-primary radio radio-xs mt-0.5"
            checked={differential === value}
            onChange={() => setDifferential(value)}
          />
          <span>
            <span className="font-medium">{t(`DIFFERENTIAL.${key}`)}</span>
            <span className="block text-base-content/60">
              {t(`DIFFERENTIAL.${help}`)}
            </span>
          </span>
        </label>
      ))}
    </fieldset>
  );
};

export default DifferentialSelect;
