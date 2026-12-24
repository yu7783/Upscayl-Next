import { useState, useEffect } from "react";

const useUpscaylVersion = () => {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    const match = navigator?.userAgent?.match(/Upscayl(?:-Next)?\/(v?[\d.]+)/);
    const detectedVersion = match?.[1];
    const show = (found: string) =>
      setVersion(found.startsWith("v") ? found : `v${found}`);
    if (detectedVersion) show(detectedVersion);
    // The browser of the Tauri app does not name the app: ask the app.
    else
      window.electron
        .getAppVersion()
        .then((full) => full && show(full.split(" ")[0]))
        .catch(() => {});
  }, []);

  return version;
};

export default useUpscaylVersion;
