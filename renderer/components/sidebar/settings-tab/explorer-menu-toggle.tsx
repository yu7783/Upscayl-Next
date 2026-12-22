import { useEffect, useState } from "react";
import { useAtomValue } from "jotai";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { ExplorerMenuStatus } from "@common/types/types";
import { translationAtom } from "@/atoms/translations-atom";
import { useToast } from "@/components/ui/use-toast";

const ExplorerMenuToggle = () => {
  const t = useAtomValue(translationAtom);
  const { toast } = useToast();
  const [status, setStatus] = useState<ExplorerMenuStatus | null>(null);
  const label = t("SETTINGS.EXPLORER_MENU.MENU_LABEL");

  const sync = async (enabled?: boolean) => {
    try {
      setStatus(
        await window.electron.invoke(ELECTRON_COMMANDS.SYNC_EXPLORER_MENU, {
          label,
          enabled,
        }),
      );
    } catch (error: any) {
      toast({
        title: t("ERRORS.GENERIC_ERROR.TITLE"),
        description: String(error?.message ?? error),
      });
    }
  };

  useEffect(() => {
    sync();
  }, []);

  if (!status?.supported) return null;

  return (
    <div className="flex flex-col gap-2">
      <p className="text-sm font-medium">{t("SETTINGS.EXPLORER_MENU.TITLE")}</p>
      <p className="text-xs text-base-content/80">
        {t("SETTINGS.EXPLORER_MENU.DESCRIPTION")}
      </p>
      <input
        type="checkbox"
        className="toggle"
        checked={status.enabled}
        onChange={() => sync(!status.enabled)}
      />
    </div>
  );
};

export default ExplorerMenuToggle;
