import { logAtom } from "../../atoms/log-atom";
import { useSetAtom } from "jotai";

/** Long video jobs report thousands of lines. Keep the page responsive. */
const MAX_LOG_LINES = 1000;

const useLogger = () => {
  const setLogData = useSetAtom(logAtom);

  const logit = (...args: any) => {
    console.log(...args);

    const data = [...args].join(" ");
    // Into the log file of the app.
    window.electron.log?.(data);
    setLogData((prevLogData) => [
      ...prevLogData.slice(1 - MAX_LOG_LINES),
      data,
    ]);
  };

  return logit;
};

export default useLogger;
