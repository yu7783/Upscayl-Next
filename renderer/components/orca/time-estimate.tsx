import { useEffect, useState } from "react";
import { useAtomValue } from "jotai";
import { localeAtom } from "@/atoms/translations-atom";
import { isProcessingAtom } from "@/atoms/user-settings-atom";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { EstimateRequest, TimeEstimate } from "@common/types/types";
import useTranslation from "../hooks/use-translation";

const INTL_CODES: Record<string, string> = { ptBR: "pt-BR", caVAL: "ca" };

/** "45 sec", "3 min 20 sec", "2 hr 5 min", in the language of the app. */
export const formatEstimate = (seconds: number, locale: string) => {
  const unit = (value: number, name: "hour" | "minute" | "second") =>
    new Intl.NumberFormat(INTL_CODES[locale] ?? locale, {
      style: "unit",
      unit: name,
      unitDisplay: "short",
    }).format(value);
  const total = Math.max(1, Math.round(seconds));
  if (total < 60) return unit(total, "second");
  if (total < 3600) {
    const rest = total % 60;
    // Seconds say nothing about ten minutes.
    return total < 600 && rest
      ? `${unit(Math.floor(total / 60), "minute")} ${unit(rest, "second")}`
      : unit(Math.round(total / 60), "minute");
  }
  const minutes = Math.round(total / 60);
  return `${unit(Math.floor(minutes / 60), "hour")} ${unit(minutes % 60, "minute")}`;
};

/**
 * How long the job will take, before it starts. Several requests, such as the
 * videos of a batch, are added up. Shows nothing when nothing is known.
 */
const TimeEstimateLine = ({ requests }: { requests: EstimateRequest[] }) => {
  const t = useTranslation();
  const locale = useAtomValue(localeAtom);
  const processing = useAtomValue(isProcessingAtom);
  const [estimate, setEstimate] = useState<TimeEstimate | null>(null);
  const asked = JSON.stringify(requests);

  useEffect(() => {
    setEstimate(null);
    const list: EstimateRequest[] = JSON.parse(asked);
    if (processing || list.length === 0) return;
    let gone = false;
    const timer = setTimeout(async () => {
      let seconds = 0;
      let measured = true;
      for (const request of list) {
        const answer: TimeEstimate | null = await window.electron
          .invoke(ELECTRON_COMMANDS.ESTIMATE_TIME, request)
          .catch(() => null);
        if (gone || !answer) return;
        seconds += answer.seconds;
        measured = measured && answer.measured;
      }
      setEstimate({ seconds, measured });
    }, 400);
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [asked, processing]);

  if (!estimate || processing) return null;
  return (
    <div role="status" className="text-xs text-base-content/70">
      <p className="font-medium">
        {t("ESTIMATE.TIME", {
          time: formatEstimate(estimate.seconds, locale),
        })}
      </p>
      {!estimate.measured && <p>{t("ESTIMATE.ROUGH")}</p>}
    </div>
  );
};

export default TimeEstimateLine;
