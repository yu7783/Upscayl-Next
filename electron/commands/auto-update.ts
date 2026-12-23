import { spawn } from "child_process";
import crypto from "crypto";
import { app, dialog, net, shell } from "electron";
import { UpdateInfo, autoUpdater } from "electron-updater";
import fs from "fs";
import os from "os";
import path from "path";
import {
  buildUpdateLauncherArgs,
  buildUpdateScript,
  detectInstallKind,
  FILE_LIST_NAME,
  findChecksum,
  getUpdatePackage,
  INSTALL_INFO_NAME,
  mergeFileLists,
  UPDATE_STARTED_NAME,
} from "../../common/update-helpers";
import { getMainWindow } from "../main-window";
import { downloadFileWithRedirects } from "../utils/download-file";
import { systemTool } from "../utils/find-executable";
import { hasActiveJobs } from "../utils/job-context";
import logit from "../utils/logit";
import { readLocalStorage } from "../utils/read-local-storage";

// The patched `fs` treats app.asar as a folder. Updating replaces the archive
// itself, so everything below works with the plain file system.
const plainFs: typeof fs = require("original-fs");

const WORK_DIR_NAME = ".update";

const TEXTS = {
  en: {
    title: "Upscayl-Next Update",
    ready: (version: string) => `Upscayl-Next ${version} is ready to install.`,
    readyDetail: "The app closes, installs the update and starts again.",
    available: (version: string) => `Upscayl-Next ${version} is available.`,
    availableDetail:
      "This copy cannot update itself. Please download the new version from the release page.",
    install: "Install and restart",
    later: "Later",
    notes: "Release notes",
    open: "Open download page",
    failed: (version: string) =>
      `Upscayl-Next ${version} could not be installed. You can keep using the current version.`,
  },
  ja: {
    title: "Upscayl-Next の更新",
    ready: (version: string) =>
      `Upscayl-Next ${version} をインストールする準備ができました。`,
    readyDetail: "アプリを終了して更新をインストールし、もう一度起動します。",
    available: (version: string) =>
      `Upscayl-Next ${version} が公開されています。`,
    availableDetail:
      "この環境では自動で更新できません。リリースページから新しいバージョンをダウンロードしてください。",
    install: "更新して再起動",
    later: "あとで",
    notes: "リリースノート",
    open: "ダウンロードページを開く",
    failed: (version: string) =>
      `Upscayl-Next ${version} をインストールできませんでした。現在のバージョンを引き続きご利用いただけます。`,
  },
};

const getTexts = async () =>
  (await readLocalStorage("language")) === "ja" ? TEXTS.ja : TEXTS.en;

/** Restarting would cancel the running job, so ask once everything is done. */
const waitUntilIdle = async () => {
  while (hasActiveJobs()) {
    await new Promise((resolve) => setTimeout(resolve, 5000));
  }
};

async function askToInstall(version: string): Promise<boolean> {
  await waitUntilIdle();
  const text = await getTexts();
  while (true) {
    const mainWindow = getMainWindow();
    if (!mainWindow || mainWindow.isDestroyed()) return false;
    const { response } = await dialog.showMessageBox(mainWindow, {
      type: "info",
      title: text.title,
      message: text.ready(version),
      detail: text.readyDetail,
      buttons: [text.install, text.later, text.notes],
      defaultId: 0,
      cancelId: 1,
      noLink: true,
    });
    if (response === 0) return true;
    if (response !== 2) {
      logit("🚫 Update postponed");
      return false;
    }
    shell.openExternal(getUpdatePackage(version).pageUrl);
  }
}

async function offerDownloadPage(version: string): Promise<void> {
  await waitUntilIdle();
  const mainWindow = getMainWindow();
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const text = await getTexts();
  const { response } = await dialog.showMessageBox(mainWindow, {
    type: "info",
    title: text.title,
    message: text.available(version),
    detail: text.availableDetail,
    buttons: [text.open, text.later],
    defaultId: 0,
    cancelId: 1,
    noLink: true,
  });
  if (response === 0) shell.openExternal(getUpdatePackage(version).pageUrl);
}

const runTool = (
  command: string,
  args: string[],
  cwd?: string,
): Promise<void> =>
  new Promise((resolve, reject) => {
    const child = spawn(command, args, {
      cwd,
      windowsHide: true,
      stdio: "ignore",
    });
    child.on("error", reject);
    child.on("close", (code) =>
      code === 0
        ? resolve()
        : reject(
            new Error(`${path.basename(command)} exited with code ${code}`),
          ),
    );
  });

const listFiles = (root: string, relative = ""): string[] =>
  plainFs
    .readdirSync(path.join(root, relative), { withFileTypes: true })
    .flatMap((entry) => {
      const name = path.join(relative, entry.name);
      return entry.isDirectory() ? listFiles(root, name) : [name];
    });

const canWriteTo = (dir: string): boolean => {
  const probe = path.join(dir, `.write-test-${process.pid}`);
  try {
    plainFs.writeFileSync(probe, "");
    plainFs.rmSync(probe, { force: true });
    return true;
  } catch {
    return false;
  }
};

const hashFile = async (file: string): Promise<string> => {
  const hash = crypto.createHash("sha256");
  for await (const chunk of plainFs.createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
};

/** Keep the cached package only while it matches the published checksum. */
async function ensurePackage(
  release: ReturnType<typeof getUpdatePackage>,
  zipPath: string,
  sha256: string,
): Promise<void> {
  if (plainFs.existsSync(zipPath)) {
    if ((await hashFile(zipPath)) === sha256) return;
    logit("⚠️ The downloaded update is damaged, downloading it again");
  }
  const downloads = path.dirname(zipPath);
  plainFs.rmSync(downloads, { recursive: true, force: true });
  fs.mkdirSync(downloads, { recursive: true });
  logit(`⬇️ Downloading ${release.zipName}`);
  // The file only gets its final name after the checksum matched.
  await downloadFileWithRedirects(release.zipUrl, zipPath, sha256, () => {});
}

async function waitForFile(file: string, timeoutMs = 30000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!plainFs.existsSync(file)) {
    if (Date.now() > deadline) throw new Error("The update did not start.");
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
}

/** Update an installation made by the downloader without using Setup.exe. */
async function updateFolderInstall(
  installDir: string,
  info: UpdateInfo,
): Promise<void> {
  const version = info.version;
  const release = getUpdatePackage(version);

  // Downloaded once: declining an update must not fetch it again every start.
  const downloads = path.join(app.getPath("userData"), "updates");
  const zipPath = path.join(downloads, release.zipName);
  const response = await net.fetch(release.checksumsUrl);
  if (!response.ok) throw new Error(`HTTP ${response.status}: checksums`);
  const sha256 = findChecksum(await response.text(), release.zipName);
  if (!sha256) throw new Error(`No checksum published for ${release.zipName}`);
  await ensurePackage(release, zipPath, sha256);

  if (!(await askToInstall(version))) return;

  // Inside the installation folder, so files are renamed instead of copied.
  const workDir = path.join(installDir, WORK_DIR_NAME);
  const stageDir = path.join(workDir, "new");
  plainFs.rmSync(workDir, { recursive: true, force: true });
  plainFs.mkdirSync(stageDir, { recursive: true });
  try {
    // The file was lying around while the dialog was open.
    await ensurePackage(release, zipPath, sha256);
    await runTool(systemTool("tar.exe"), ["-xf", zipPath, "-C", stageDir]);
    const exeName = path.basename(process.execPath);
    for (const required of [exeName, path.join("resources", "app.asar")]) {
      if (!plainFs.statSync(path.join(stageDir, required)).isFile()) {
        throw new Error(`The update package is incomplete: ${required}`);
      }
    }

    // Listed before anything is replaced: an uninstall then finds all files.
    const listPath = path.join(installDir, FILE_LIST_NAME);
    plainFs.writeFileSync(
      listPath,
      `\uFEFF${mergeFileLists(plainFs.readFileSync(listPath, "utf8"), listFiles(stageDir)).join("\r\n")}\r\n`,
      "utf8",
    );
    const infoText = plainFs.readFileSync(
      path.join(installDir, INSTALL_INFO_NAME),
      "utf8",
    );
    plainFs.writeFileSync(
      path.join(stageDir, INSTALL_INFO_NAME),
      JSON.stringify(
        {
          ...JSON.parse(infoText.replace(/^\uFEFF/, "")),
          version,
          updatedAt: new Date().toISOString(),
          source: release.pageUrl,
        },
        null,
        2,
      ),
      "utf8",
    );

    const scriptPath = path.join(
      os.tmpdir(),
      `upscayl-next-update-${process.pid}.ps1`,
    );
    // Windows PowerShell 5.1 needs the BOM to read the file as UTF-8.
    plainFs.writeFileSync(
      scriptPath,
      `\uFEFF${buildUpdateScript({
        installDir,
        stageDir,
        backupDir: path.join(workDir, "old"),
        workDir,
        exeName,
        version,
        appPid: process.pid,
        logPath: path.join(app.getPath("userData"), "update.log"),
        failureMessage: (await getTexts()).failed(version),
      })}`,
      "utf8",
    );
    const powershell = systemTool("WindowsPowerShell\\v1.0\\powershell.exe");
    await runTool(
      powershell,
      buildUpdateLauncherArgs(powershell, scriptPath),
      os.tmpdir(), // Not the installation folder, which would then be in use.
    );
    await waitForFile(path.join(workDir, UPDATE_STARTED_NAME));
  } catch (error) {
    plainFs.rmSync(workDir, { recursive: true, force: true });
    const mainWindow = getMainWindow();
    if (mainWindow && !mainWindow.isDestroyed()) {
      const text = await getTexts();
      dialog.showMessageBox(mainWindow, {
        type: "warning",
        title: text.title,
        message: text.failed(version),
        noLink: true,
      });
    }
    throw error;
  }
  logit(`🔄 Restarting to install ${version}`);
  app.quit();
}

async function installWithSetup(info: UpdateInfo): Promise<void> {
  await autoUpdater.downloadUpdate();
  if (await askToInstall(info.version)) autoUpdater.quitAndInstall();
}

/** Look for a new version and offer to install it. Never throws. */
export async function checkForAppUpdates(): Promise<void> {
  try {
    if ((await readLocalStorage("autoUpdate")) === false) {
      logit("🚀 Auto Update is disabled");
      return;
    }
    autoUpdater.logger = null;
    autoUpdater.autoDownload = false;
    autoUpdater.autoInstallOnAppQuit = false;
    const result = await autoUpdater.checkForUpdates();
    if (!result?.isUpdateAvailable) return;
    const info = result.updateInfo;
    logit(`🆕 Update available: ${info.version}`);

    if (process.platform !== "win32") {
      await installWithSetup(info);
      return;
    }
    const installDir = path.dirname(process.execPath);
    const kind = detectInstallKind(fs.readdirSync(installDir));
    if (kind === "nsis") await installWithSetup(info);
    else if (kind === "folder" && canWriteTo(installDir)) {
      await updateFolderInstall(installDir, info);
    } else await offerDownloadPage(info.version);
  } catch (error: any) {
    // Being offline is normal and must not disturb the user.
    logit("⚠️ Update failed: ", error?.message ?? error);
  }
}
