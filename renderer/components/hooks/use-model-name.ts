import { MODELS } from "@common/models-list";
import {
  ANIME_VIDEO_ID,
  Effort,
  effortMixes,
  isOrcaId,
  ORCA_AUTO_ID,
  ORCA_KEYS,
} from "@common/orca";
import useTranslation from "./use-translation";

export const EFFORT_KEYS = {
  low: "LOW",
  medium: "MEDIUM",
  high: "HIGH",
  xhigh: "XHIGH",
} as const;

/**
 * The name to show for a model id. "Auto" is called "Automatic" for pictures,
 * where it chooses a model, and "Orca SR Auto" for videos, where it mixes.
 * With an effort that mixes, the level is named too; the names of results
 * ("orca-sr-auto-x2-high") are read the same way.
 */
const useModelName = () => {
  const t = useTranslation();
  const name = (id: string, pictures = true, effort?: Effort): string => {
    const level = (["high", "xhigh"] as const).find(
      (l) => id === `${ORCA_AUTO_ID}-${l}`,
    );
    if (level) return name(ORCA_AUTO_ID, pictures, level);
    if (id === ORCA_AUTO_ID && effortMixes(effort))
      return `${name(id, pictures)} · ${t(`EFFORT.${EFFORT_KEYS[effort]}`)}`;
    if (id === ORCA_AUTO_ID && pictures) return t("ORCA.AUTO_PICTURE");
    if (isOrcaId(id)) return t(`ORCA.${ORCA_KEYS[id]}`);
    if (id === ANIME_VIDEO_ID) return "AnimeVideo v3";
    if (id in MODELS) return t(`APP.MODEL_SELECTION.MODELS.${id}.NAME` as any);
    return id;
  };
  return name;
};

export default useModelName;
