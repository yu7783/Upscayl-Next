import { execFile } from "child_process";
import { app } from "electron";
import fs from "fs";
import path from "path";
import { pipeline } from "stream/promises";
import { promisify } from "util";
import yauzl from "yauzl";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { FfmpegInstallProgress, FfmpegStatus } from "../../common/types/types";
import { getMainWindow } from "../main-window";
import { downloadFileWithRedirects } from "../utils/download-file";
import { getManagedFfmpegDir } from "../utils/ffmpeg-location";
import logit from "../utils/logit";
import { checkFfmpegStatus } from "./video-info";

/**
 * Release build by Gyan Doshi, one of the two Windows builds that ffmpeg.org
 * links to. The version and checksum are fixed, so the file cannot change
 * without a new release of this app.
 */
const PACKAGE = {
  url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
  sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
};

const WANTED = /^[^/]+\/(?:bin\/(ffmpeg\.exe|ffprobe\.exe)|(LICENSE(?:\.txt)?))$/;

/** Unpack only the two programs and the license, without their folders. */
export async function extractFfmpeg(zipFile: string, dir: string) {
  const zip = await new Promise<yauzl.ZipFile>((resolve, reject) =>
    yauzl.open(zipFile, { lazyEntries: true, autoClose: false }, (error, z) =>
      error ? reject(error) : resolve(z),
    ),
  );
  try {
    await new Promise<void>((resolve, reject) => {
      zip.on("error", reject);
      zip.on("end", resolve);
      zip.on("entry", (entry: yauzl.Entry) => {
        const match = entry.fileName.match(WANTED);
        if (!match) {
          zip.readEntry();
          return;
        }
        zip.openReadStream(entry, (error, stream) => {
          if (error) {
            reject(error);
            return;
          }
          const target = path.join(dir, match[1] ?? match[2]);
          pipeline(stream, fs.createWriteStream(target)).then(
            () => zip.readEntry(),
            reject,
          );
        });
      });
      zip.readEntry();
    });
  } finally {
    zip.close();
  }
  for (const name of ["ffmpeg.exe", "ffprobe.exe"]) {
    if (!fs.existsSync(path.join(dir, name))) {
      throw new Error(`The FFmpeg package does not contain ${name}.`);
    }
  }
}

/** Virus scanners keep new programs open for a moment. */
const replaceFolder = async (from: string, to: string) => {
  const retry = { recursive: true, force: true, maxRetries: 10, retryDelay: 200 };
  await fs.promises.rm(to, retry);
  for (let attempt = 1; ; attempt += 1) {
    try {
      await fs.promises.rename(from, to);
      return;
    } catch (error) {
      if (attempt >= 20) throw error;
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }
};

let activeInstall: AbortController | null = null;

export async function handleInstallFfmpeg(): Promise<FfmpegStatus> {
  if (activeInstall) throw new Error("FFmpeg is already being installed.");
  if (!checkFfmpegStatus().canInstall) {
    throw new Error("FFmpeg can only be installed from the app on Windows.");
  }
  const controller = new AbortController();
  activeInstall = controller;
  const send = (progress: FfmpegInstallProgress) => {
    const window = getMainWindow();
    if (!window || window.isDestroyed()) return;
    window.webContents.send(ELECTRON_COMMANDS.INSTALL_FFMPEG_PROGRESS, progress);
  };

  const target = getManagedFfmpegDir(app.getPath("userData"));
  const workDir = `${target}.new`;
  try {
    logit("⬇️ Installing FFmpeg from ", PACKAGE.url);
    await fs.promises.rm(workDir, { recursive: true, force: true });
    await fs.promises.mkdir(workDir, { recursive: true });
    const zipFile = path.join(workDir, "ffmpeg.zip");
    let lastPercent = -1;
    await downloadFileWithRedirects(
      PACKAGE.url,
      zipFile,
      PACKAGE.sha256,
      (downloaded, total) => {
        const percent = total > 0 ? Math.floor((downloaded / total) * 100) : 0;
        if (percent === lastPercent) return;
        lastPercent = percent;
        send({ stage: "downloading", percent });
      },
      controller.signal,
    );
    send({ stage: "installing", percent: 100 });
    await extractFfmpeg(zipFile, workDir);
    await fs.promises.rm(zipFile, { force: true });
    // The first start is slow while a virus scanner looks at the program.
    for (const name of ["ffmpeg.exe", "ffprobe.exe"]) {
      await promisify(execFile)(path.join(workDir, name), ["-version"], {
        windowsHide: true,
        timeout: 120000,
      });
    }
    controller.signal.throwIfAborted();
    await replaceFolder(workDir, target);
    logit("✅ FFmpeg installed in ", target);
    return checkFfmpegStatus();
  } finally {
    activeInstall = null;
    await fs.promises
      .rm(workDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
      .catch((error) => logit("⚠️ Could not remove temporary files: ", error));
  }
}

export const cancelFfmpegInstall = () => activeInstall?.abort();
