import { ipcRenderer, contextBridge, webUtils } from "electron";
import {
  getAppVersion,
  getDeviceSpecs,
  getPlatform,
} from "./utils/get-device-specs";
import { ELECTRON_COMMANDS } from "../common/electron-commands";

// The page may only talk on the channels of this app.
const CHANNELS = new Set<string>([
  ...Object.values(ELECTRON_COMMANDS),
  "get-gpu-info",
  "get-app-version",
]);
const assertChannel = (command: string) => {
  if (!CHANNELS.has(command)) throw new Error(`Unknown channel: ${command}`);
};

// 'ipcRenderer' will be available in index.js with the method 'window.electron'
contextBridge.exposeInMainWorld("electron", {
  send: (command: string, payload: any) => {
    assertChannel(command);
    ipcRenderer.send(command, payload);
  },
  on: (command: string, func: (...args: any) => any) => {
    assertChannel(command);
    const subscription = (event: Electron.IpcRendererEvent, ...args: any[]) => {
      func(event, ...args);
    };
    ipcRenderer.on(command, subscription);
    return () => {
      ipcRenderer.removeListener(command, subscription);
    };
  },
  off: (command: string, func: (...args: any) => any) =>
    ipcRenderer.removeListener(command, func),
  invoke: (command: string, payload: any) => {
    assertChannel(command);
    return ipcRenderer.invoke(command, payload);
  },
  // File.path no longer exists since Electron 32.
  getPathForFile: (file: File) => webUtils.getPathForFile(file),
  platform: getPlatform(),
  getSystemInfo: async () => await getDeviceSpecs(),
  getAppVersion: async () => await getAppVersion(),
});
