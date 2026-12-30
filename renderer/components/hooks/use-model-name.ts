import { MODELS } from "@common/models-list";
import {
  EFFORT_NAMES,
  isOrcaId,
  ORCA_AUTO_ID,
  ORCA_KEYS,
  planEffort,
} from "@common/orca";
import useTranslation from "./use-translation";

/**
 * The name to show for a model id. "Auto" is called "Automatic" for pictures,
 * where it chooses a model, and "Orca SR Auto" for videos, where it mixes.
 */
const useModelName = () => {
  const t = useTranslation();
  return (id: string, pictures = true): string => {
    if (id === ORCA_AUTO_ID && pictures) return t("ORCA.AUTO_PICTURE");
    const effort = planEffort(id);
    if (effort) return `${t("ORCA.AUTO_PICTURE")} (${EFFORT_NAMES[effort]})`;
    if (isOrcaId(id)) return t(`ORCA.${ORCA_KEYS[id]}`);
    if (id in MODELS) return t(`APP.MODEL_SELECTION.MODELS.${id}.NAME` as any);
    return id;
  };
};

export default useModelName;
