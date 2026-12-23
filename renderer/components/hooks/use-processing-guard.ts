import { useCallback } from "react";
import { useStore } from "jotai";
import { isProcessingAtom } from "@/atoms/user-settings-atom";
import { useToast } from "@/components/ui/use-toast";
import useTranslation from "./use-translation";

/**
 * For everything that would replace the input or start a second job. Returns
 * true, and says why, while a job is running. The store is read at call time,
 * so it is also right in old event handlers and after a dialog was closed.
 */
const useProcessingGuard = () => {
  const store = useStore();
  const t = useTranslation();
  const { toast } = useToast();

  return useCallback(() => {
    if (!store.get(isProcessingAtom)) return false;
    toast({ description: t("APP.SCALE_SELECTION.IN_PROGRESS_BUTTON_TITLE") });
    return true;
  }, [store, t, toast]);
};

export default useProcessingGuard;
