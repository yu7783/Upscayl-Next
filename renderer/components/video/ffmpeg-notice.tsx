import { useEffect, useState } from "react";
import { useAtom, useAtomValue } from "jotai";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import { FfmpegInstallProgress, FfmpegStatus } from "@common/types/types";
import { translationAtom } from "@/atoms/translations-atom";
import {
  ffmpegInstallAtom,
  FfmpegInstallState,
} from "@/atoms/user-settings-atom";

/** Explains that FFmpeg is missing and installs it when the user asks. */
const FfmpegNotice = ({
  status,
  onInstalled,
}: {
  status: FfmpegStatus;
  onInstalled: (status: FfmpegStatus) => void;
}) => {
  const t = useAtomValue(translationAtom);
  // Shared, because the notice is shown in two places at once.
  const [install, setInstall] = useAtom(ffmpegInstallAtom);
  const [error, setError] = useState("");

  useEffect(() => {
    const unsubscribe = window.electron.on(
      ELECTRON_COMMANDS.INSTALL_FFMPEG_PROGRESS,
      (_, progress: FfmpegInstallProgress) =>
        setInstall((current: FfmpegInstallState) =>
          current ? progress : current,
        ),
    );
    return () => {
      if (typeof unsubscribe === "function") unsubscribe();
    };
  }, [setInstall]);

  const installHandler = async () => {
    setError("");
    setInstall({ stage: "downloading", percent: 0 });
    try {
      onInstalled(
        await window.electron.invoke(ELECTRON_COMMANDS.INSTALL_FFMPEG),
      );
    } catch (reason: any) {
      const message = String(reason?.message ?? reason);
      if (!/abort/i.test(message)) {
        setError(message.replace(/^Error invoking remote method '.*?': /, ""));
      }
    } finally {
      setInstall(null);
    }
  };

  return (
    <div className="text-left">
      <p className="font-semibold">{t("VIDEO_UPSCAYL.FFMPEG_MISSING_TITLE")}</p>
      <p className="mt-1 text-base-content/80">
        {status.canInstall
          ? t("VIDEO_UPSCAYL.FFMPEG_INSTALL_DESCRIPTION")
          : t("VIDEO_UPSCAYL.FFMPEG_MISSING_DESCRIPTION")}
      </p>
      {status.canInstall && !install && (
        <button
          type="button"
          className="btn btn-primary btn-sm mt-2"
          onClick={installHandler}
        >
          {t("VIDEO_UPSCAYL.FFMPEG_INSTALL_BUTTON")}
        </button>
      )}
      {install && (
        <div className="mt-2 text-base-content">
          <p>
            {install.stage === "downloading"
              ? t("VIDEO_UPSCAYL.FFMPEG_DOWNLOADING", {
                  percent: String(install.percent),
                })
              : t("VIDEO_UPSCAYL.FFMPEG_INSTALLING")}
          </p>
          <progress
            className="progress progress-primary mt-1 w-full"
            value={install.stage === "downloading" ? install.percent : undefined}
            max={100}
          />
          {install.stage === "downloading" && (
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              onClick={() =>
                window.electron.send(
                  ELECTRON_COMMANDS.CANCEL_INSTALL_FFMPEG,
                  null,
                )
              }
            >
              {t("VIDEO_UPSCAYL.FFMPEG_CANCEL")}
            </button>
          )}
        </div>
      )}
      {error && <p className="mt-2 break-words text-error">{error}</p>}
    </div>
  );
};

export default FfmpegNotice;
