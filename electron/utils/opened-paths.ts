import { app } from "electron";
import electronIsDev from "electron-is-dev";
import fs from "fs";
import path from "path";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import type { OpenedPath } from "../../common/open-paths";
import { getMainWindow } from "../main-window";

/** Explorer starts the app once per selected file, almost at the same time. */
const SAME_SELECTION_MS = 2000;
const DELIVERY_DELAY_MS = 300;

let selection: OpenedPath[] = [];
let lastAdded = 0;
let rendererReady = false;
let timer: NodeJS.Timeout | undefined;

/** Move away from a folder whose content somebody else may control. */
export function useSafeWorkingDirectory(
  directory = app.getPath("userData"),
): void {
  try {
    fs.mkdirSync(directory, { recursive: true });
    process.chdir(directory);
  } catch (error) {
    console.error("Could not change the working directory:", error);
  }
}

/** Files and folders among the command line arguments. */
export function parseOpenedPaths(
  argv: readonly string[],
  workingDirectory = process.cwd(),
): OpenedPath[] {
  return argv
    .slice(electronIsDev ? 2 : 1)
    .filter((argument) => argument && !argument.startsWith("-"))
    .flatMap((argument) => {
      const resolved = path.resolve(workingDirectory, argument);
      try {
        const isFolder = fs.statSync(resolved).isDirectory();
        return [{ path: resolved, isFolder }];
      } catch {
        return [];
      }
    });
}

const deliver = () => {
  const window = getMainWindow();
  if (!rendererReady || !window || window.isDestroyed()) return;
  window.webContents.send(ELECTRON_COMMANDS.OPEN_PATHS, selection);
};

export function addOpenedPaths(items: readonly OpenedPath[]): void {
  if (items.length === 0) return;
  const now = Date.now();
  if (now - lastAdded > SAME_SELECTION_MS && rendererReady) selection = [];
  lastAdded = now;
  for (const item of items) {
    if (!selection.some(({ path: known }) => known === item.path)) {
      selection.push(item);
    }
  }
  clearTimeout(timer);
  timer = setTimeout(deliver, DELIVERY_DELAY_MS);
}

/** Called by the page once it can show files. */
export function handleGetOpenedPaths(): OpenedPath[] {
  rendererReady = true;
  return selection;
}

/** Returns false when another window is already open and takes the files. */
export function claimSingleInstance(): boolean {
  const own = parseOpenedPaths(process.argv);
  if (!app.requestSingleInstanceLock({ paths: own })) return false;
  addOpenedPaths(own);
  app.on("second-instance", (_event, _argv, _directory, data: any) => {
    const window = getMainWindow();
    if (window && !window.isDestroyed()) {
      if (window.isMinimized()) window.restore();
      window.show();
      window.focus();
    }
    if (Array.isArray(data?.paths)) addOpenedPaths(data.paths);
  });
  // macOS sends files as events instead of arguments.
  app.on("open-file", (event, file) => {
    event.preventDefault();
    try {
      addOpenedPaths([
        { path: file, isFolder: fs.statSync(file).isDirectory() },
      ]);
    } catch {}
  });
  return true;
}
