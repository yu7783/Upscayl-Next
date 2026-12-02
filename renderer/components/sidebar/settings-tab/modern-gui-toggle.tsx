import React from "react";
import { useAtom, useAtomValue } from "jotai";
import { modernGuiAtom } from "@/atoms/user-settings-atom";
import { translationAtom } from "@/atoms/translations-atom";
import { FlaskIcon } from "@/components/icons/original-icons";

const ModernGuiToggle = () => {
  const [modernGui, setModernGui] = useAtom(modernGuiAtom);
  const t = useAtomValue(translationAtom);

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-start justify-between gap-3">
        <div className="flex flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <FlaskIcon className="h-4 w-4 text-primary" />
            <p className="text-sm font-semibold">
              {t("SETTINGS.EXPERIMENTAL_MODERN_GUI.TITLE")}
            </p>
            <span className="badge badge-primary badge-outline badge-xs font-semibold uppercase tracking-wider">
              {t("MODERN_GUI.EXPERIMENTAL_BADGE")}
            </span>
          </div>
          <p className="text-xs leading-relaxed text-base-content/70">
            {t("SETTINGS.EXPERIMENTAL_MODERN_GUI.DESCRIPTION")}
          </p>
        </div>
        <input
          type="checkbox"
          className="toggle toggle-primary shrink-0"
          checked={modernGui}
          onChange={(e) => setModernGui(e.target.checked)}
          aria-label={t("SETTINGS.EXPERIMENTAL_MODERN_GUI.TITLE")}
        />
      </div>
    </div>
  );
};

export default ModernGuiToggle;
