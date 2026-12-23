import { app, BrowserWindow, shell } from "electron";
import { getPlatform } from "./utils/get-device-specs";
import { join } from "path";
import { ELECTRON_COMMANDS } from "../common/electron-commands";
import { fetchLocalStorage } from "./utils/config-variables";
import { isSafeExternalUrl } from "../common/external-url";
import electronIsDev from "electron-is-dev";
import { format } from "url";
import { FEATURE_FLAGS } from "../common/feature-flags";
import { checkForAppUpdates } from "./commands/auto-update";

let mainWindow: BrowserWindow | undefined;

const openExternalUrl = (url: string) => {
  if (isSafeExternalUrl(url)) shell.openExternal(url);
};

/** The page only copies text and shows videos full screen. */
const ALLOWED_PERMISSIONS = ["clipboard-sanitized-write", "fullscreen"];

const restrictPermissions = (session: Electron.Session) => {
  session.setPermissionRequestHandler((_contents, permission, callback) =>
    callback(ALLOWED_PERMISSIONS.includes(permission)),
  );
  session.setPermissionCheckHandler((_contents, permission) =>
    ALLOWED_PERMISSIONS.includes(permission),
  );
};

const createMainWindow = () => {
  console.log("📂 DIRNAME", __dirname);
  console.log("🚃 App Path: ", app.getAppPath());

  mainWindow = new BrowserWindow({
    icon: join(__dirname, "build", "icon.png"),
    width: 1300,
    height: 940,
    minHeight: 500,
    minWidth: 600,
    show: false,
    backgroundColor: "#171717",
    webPreferences: {
      nodeIntegration: false,
      contextIsolation: true,
      // The preload script requires local modules, which a sandbox forbids.
      sandbox: false,
      // The dev server page (http://localhost) must load file:// images. The
      // packaged page is itself a file:// page and does not need this.
      webSecurity: !electronIsDev,
      preload: join(__dirname, "preload.js"),
    },
    titleBarStyle: getPlatform() === "mac" ? "hiddenInset" : "default",
  });

  const url = electronIsDev
    ? "http://localhost:8000"
    : format({
        pathname: join(__dirname, "../../renderer/out/index.html"),
        protocol: "file:",
        slashes: true,
      });

  mainWindow.loadURL(url);

  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    openExternalUrl(url);
    return { action: "deny" };
  });

  // A link without target="_blank" must not replace the app itself.
  mainWindow.webContents.on("will-navigate", (event, target) => {
    if (target === mainWindow?.webContents.getURL()) return;
    event.preventDefault();
    openExternalUrl(target);
  });

  mainWindow.once("ready-to-show", () => {
    if (!mainWindow) return;
    mainWindow.show();
  });

  // The settings can only be read once the page has been loaded.
  mainWindow.webContents.once("did-finish-load", () => {
    fetchLocalStorage();
    mainWindow?.webContents.send(ELECTRON_COMMANDS.OS, getPlatform());
    if (!electronIsDev && !FEATURE_FLAGS.APP_STORE_BUILD) checkForAppUpdates();
  });

  mainWindow.setMenuBarVisibility(false);
  restrictPermissions(mainWindow.webContents.session);

  // Jobs may still report while the app quits: they must find no window.
  mainWindow.on("closed", () => {
    mainWindow = undefined;
  });
};

const getMainWindow = () => {
  return mainWindow;
};

export { createMainWindow, getMainWindow };
