import { logAtom } from "../../atoms/log-atom";
import log from "electron-log/renderer";
import { useSetAtom } from "jotai";

/** Long video jobs report thousands of lines. Keep the page responsive. */
const MAX_LOG_LINES = 1000;

const useLogger = () => {
  const setLogData = useSetAtom(logAtom);

  const logit = (...args: any) => {
    log.log(...args);

    const data = [...args].join(" ");
    setLogData((prevLogData) => [
      ...prevLogData.slice(1 - MAX_LOG_LINES),
      data,
    ]);
  };

  return logit;
};

export default useLogger;
