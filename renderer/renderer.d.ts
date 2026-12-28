import type { OpenedPath } from "../common/open-paths";

export interface IElectronAPI {
  /** Returns a function that ends the subscription. */
  on: (command, func?) => () => void;
  off: (command, func?) => void;
  send: <T>(command, func?: T) => void;
  invoke: (command, func?) => any;
  platform: "mac" | "win" | "linux";
  getSystemInfo: () => Promise<{
    platform: string | undefined;
    release: string;
    arch: string | undefined;
    model: string;
    cpuCount: number;
    gpu: Record<string, any>;
  }>;
  getAppVersion: () => Promise<string>;
  // Missing in a plain browser, see lib/bridge.ts.
  onFileDrop?: (func: (items: OpenedPath[]) => void) => () => void;
  localFileUrl?: (path: string) => string;
  openExternal?: (url: string) => void;
  log?: (line: string) => void;
  /** Asks where to save; false if cancelled. */
  saveTextFile?: (name: string, text: string) => Promise<boolean>;
}

declare global {
  interface Window {
    electron: IElectronAPI;
  }
}
