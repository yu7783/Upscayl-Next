import { useAtomValue } from "jotai";
import { effortAtom } from "@/atoms/user-settings-atom";
import useAnalysis from "../hooks/use-analysis";
import useModelName from "../hooks/use-model-name";
import useTranslation from "../hooks/use-translation";
import { DEFAULT_EFFORT, ORCA_AUTO_ID, shownVideoModel } from "@common/orca";
import useOrcaFamily from "../hooks/use-orca-family";

const KINDS = { photo: "PHOTO", anime: "ANIME", text: "TEXT" } as const;

/**
 * What was recognised in the loaded file and which model fits. Nothing changes
 * until the button is pressed.
 */
const MediaSuggestion = ({
  path,
  selected,
  video = false,
  disabled,
  onUse,
}: {
  path: string;
  selected: string;
  video?: boolean;
  disabled: boolean;
  onUse: (model: string) => void;
}) => {
  const t = useTranslation();
  const modelName = useModelName();
  const effort = useAtomValue(effortAtom);
  const automatic = !video && selected === ORCA_AUTO_ID;
  // The effort only limits "Automatic"; other choices hear what fits.
  const analysis = useAnalysis(path, automatic ? effort : DEFAULT_EFFORT);
  const family = useOrcaFamily();
  if (!analysis) return null;

  const shown = (id: string) => (video ? shownVideoModel(id, family) : id);
  const suggested = analysis.suggestedModel;
  return (
    <div
      role="status"
      className="flex flex-col items-start gap-1 rounded-btn border border-base-content/10 bg-base-200/60 p-2.5 text-xs"
    >
      <p className="font-medium">
        {analysis.reason === "mixed"
          ? t("SUGGEST.MIXED")
          : t(`SUGGEST.${KINDS[analysis.kind]}`)}
      </p>
      <p className="text-base-content/70">
        {t(automatic ? "SUGGEST.AUTO_WILL_USE" : "SUGGEST.MODEL", {
          model: modelName(shown(suggested), !video),
        })}
      </p>
      {!automatic &&
        (shown(selected) === shown(suggested) ? (
          <p className="text-base-content/70">{t("SUGGEST.IN_USE")}</p>
        ) : (
          <button
            type="button"
            className="btn btn-outline btn-xs"
            disabled={disabled}
            onClick={() => onUse(suggested)}
          >
            {t("SUGGEST.USE")}
          </button>
        ))}
    </div>
  );
};

export default MediaSuggestion;
