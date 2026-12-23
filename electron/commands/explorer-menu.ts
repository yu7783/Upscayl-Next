import { execFile } from "child_process";
import { app } from "electron";
import settings from "electron-settings";
import fs from "fs";
import os from "os";
import path from "path";
import { promisify } from "util";
import {
  buildExplorerMenuFile,
  explorerMenuKeys,
  upgradeUninstaller,
} from "../../common/explorer-menu";
import { FEATURE_FLAGS } from "../../common/feature-flags";
import { ExplorerMenuStatus } from "../../common/types/types";
import { systemTool } from "../utils/find-executable";
import logit from "../utils/logit";

const run = promisify(execFile);
const ENABLED_SETTING = "explorer-menu";
const WRITTEN_SETTING = "explorer-menu-written";

const isSupported = () =>
  process.platform === "win32" &&
  app.isPackaged &&
  !FEATURE_FLAGS.APP_STORE_BUILD;

/** The portable ZIP must not leave traces behind unless asked to. */
const isInstalled = () =>
  ["uninstall.ps1", "Uninstall Upscayl-Next.exe"].some((name) =>
    fs.existsSync(path.join(path.dirname(process.execPath), name)),
  );

const updateUninstaller = () => {
  const file = path.join(path.dirname(process.execPath), "uninstall.ps1");
  try {
    if (!fs.existsSync(file)) return;
    const upgraded = upgradeUninstaller(fs.readFileSync(file, "utf8"));
    if (upgraded) fs.writeFileSync(file, upgraded, "utf8");
  } catch (error) {
    logit("⚠️ Could not update the uninstaller: ", error);
  }
};

const applyRegistryFile = async (content: string) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "upscayl-menu-"));
  try {
    const file = path.join(dir, "menu.reg");
    // Registry files are UTF-16 with a byte order mark.
    fs.writeFileSync(file, `\ufeff${content}`, "utf16le");
    await run(systemTool("reg.exe"), ["import", file], { windowsHide: true });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
};

const isRegistered = async () => {
  try {
    await run(systemTool("reg.exe"), ["query", explorerMenuKeys()[0]], {
      windowsHide: true,
    });
    return true;
  } catch {
    return false;
  }
};

/** Bring the menu entries in line with the setting, the path and the language. */
async function syncExplorerMenu({
  label,
  enabled,
}: {
  label: string;
  enabled?: boolean;
}): Promise<ExplorerMenuStatus> {
  if (!isSupported()) return { supported: false, enabled: false };
  updateUninstaller();
  if (typeof enabled === "boolean") {
    await settings.set(ENABLED_SETTING, enabled);
  }
  const saved = await settings.get(ENABLED_SETTING);
  const wanted = typeof saved === "boolean" ? saved : isInstalled();
  try {
    if (wanted) {
      const content = buildExplorerMenuFile({
        exePath: process.execPath,
        label,
      });
      const upToDate =
        (await settings.get(WRITTEN_SETTING)) === content &&
        (await isRegistered());
      if (!upToDate) {
        await applyRegistryFile(content);
        await settings.set(WRITTEN_SETTING, content);
      }
    } else if (await settings.get(WRITTEN_SETTING)) {
      await applyRegistryFile(buildExplorerMenuFile(null));
      await settings.unset(WRITTEN_SETTING);
    }
  } catch (error) {
    logit("⚠️ Could not update the Explorer menu: ", error);
    if (typeof enabled === "boolean") throw error;
  }
  return { supported: true, enabled: wanted };
}

let queue: Promise<unknown> = Promise.resolve();

/** One request at a time: the last one decides what the menu says. */
export function handleSyncExplorerMenu(
  _event: unknown,
  request: { label: string; enabled?: boolean },
): Promise<ExplorerMenuStatus> {
  const result = queue.then(() => syncExplorerMenu(request));
  queue = result.catch(() => {});
  return result;
}
