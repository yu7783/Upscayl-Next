import { useEffect, useState } from "react";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { OrcaFamily } from "@common/types/types";

let asked: Promise<OrcaFamily | null> | null = null;

/** The Orca SR models that are there; asked from the app once. */
const useOrcaFamily = () => {
  const [family, setFamily] = useState<OrcaFamily | null>(null);
  useEffect(() => {
    let gone = false;
    asked ??= window.electron
      .invoke(ELECTRON_COMMANDS.ORCA_FAMILY)
      .catch(() => null);
    asked.then((found) => !gone && setFamily(found ?? null));
    return () => {
      gone = true;
    };
  }, []);
  return family;
};

export default useOrcaFamily;
