/**
 * The `window.electron` interface of the page inside the Tauri app. Electron has
 * its own preload, and a plain browser gets nothing.
 */
import { getVersion } from "@tauri-apps/api/app";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ELECTRON_COMMANDS } from "@common/electron-commands";
import type { OpenedPath } from "@common/open-paths";

type Listener = (event: unknown, ...args: any[]) => void;

const CHANNELS = new Set<string>([
  ...Object.values(ELECTRON_COMMANDS),
  "get-gpu-info",
  "get-app-version",
]);
const assertChannel = (command: string) => {
  if (!CHANNELS.has(command)) throw new Error(`Unknown channel: ${command}`);
};

const listeners = new Map<string, Set<{ func: Listener }>>();
const dropListeners = new Set<(items: OpenedPath[]) => void>();

/** A listener that throws must not keep the others from running. */
const safely = (run: () => void) => {
  try {
    run();
  } catch (error) {
    console.error(error);
  }
};

const inTauri = () =>
  typeof window !== "undefined" &&
  "__TAURI_INTERNALS__" in window &&
  !window.electron;

/**
 * One listener for everything, registered before anything is sent: events that
 * arrive earlier than their registration would be lost.
 */
let ready: Promise<unknown> = Promise.resolve();

const call = <T = any>(command: string, args?: Record<string, unknown>) =>
  ready
    .then(() => invoke<T>(command, args))
    .catch((error) => {
      // Rust rejects with a plain string.
      throw error instanceof Error ? error : new Error(String(error));
    });

const report = (error: unknown) => console.error(error);

const channelInvoke = (channel: string, payload?: unknown) =>
  call("ipc_invoke", { channel, payload: payload ?? null });

const openExternal = (url: string) => {
  call("open_external", { url }).catch(report);
};

/** Links to the web leave the app. The page itself never navigates away. */
const handleLinkClick = (event: MouseEvent) => {
  const link = (event.target as Element | null)?.closest?.("a[href]");
  if (!(link instanceof HTMLAnchorElement)) return;
  const url = new URL(link.href, location.href);
  if (url.protocol === "blob:" || url.origin === location.origin) return;
  event.preventDefault();
  openExternal(url.href);
};

const install = () => {
  ready = Promise.all([
    listen<{ channel: string; data: unknown }>("upn", ({ payload }) => {
      listeners.get(payload.channel)?.forEach(({ func }) => {
        safely(() => func({}, payload.data));
      });
    }),
    listen<OpenedPath[]>("upn-drop", ({ payload }) => {
      dropListeners.forEach((func) => safely(() => func(payload)));
    }),
  ]).catch(report);

  window.electron = {
    send: (command: string, payload?: unknown) => {
      assertChannel(command);
      call("ipc_send", { channel: command, payload: payload ?? null }).catch(
        report,
      );
    },
    invoke: (command: string, payload?: unknown) => {
      assertChannel(command);
      return channelInvoke(command, payload);
    },
    on: (command: string, func: Listener) => {
      assertChannel(command);
      const subscription = { func };
      const set = listeners.get(command) ?? new Set();
      listeners.set(command, set.add(subscription));
      return () => {
        set.delete(subscription);
      };
    },
    off: (command: string, func: Listener) => {
      const set = listeners.get(command);
      set?.forEach((subscription) => {
        if (subscription.func === func) set.delete(subscription);
      });
    },
    // Version 3 is for Windows; the others are only for running from source.
    platform: navigator.userAgent.includes("Windows")
      ? "win"
      : navigator.userAgent.includes("Mac")
        ? "mac"
        : "linux",
    getSystemInfo: () => call("system_info"),
    getAppVersion: async () => `${await getVersion()} (Sirius) FOSS`,
    onFileDrop: (func) => {
      dropListeners.add(func);
      return () => {
        dropListeners.delete(func);
      };
    },
    localFileUrl: (path: string) => convertFileSrc(path),
    openExternal,
    log: (line: string) => {
      call("page_log", { line }).catch(() => {});
    },
    saveTextFile: (name: string, text: string) =>
      call("save_text_file", { name, text }),
  };

  document.addEventListener("click", handleLinkClick);
};

if (inTauri()) install();

/** Sends every change of localStorage to settings.json, which is the truth. */
const mirrorStorage = () => {
  // One after the other: the calls run on several threads, and an older value
  // must not overtake a newer one.
  let saved: Promise<unknown> = Promise.resolve();
  const save = (key: string | null, value: string | null) => {
    saved = saved
      .then(() =>
        channelInvoke(ELECTRON_COMMANDS.UI_SETTINGS_SET, { key, value }),
      )
      .catch(report);
  };
  // Patched on the prototype: assigning to localStorage would store an item.
  const { setItem, removeItem, clear } = Storage.prototype;
  Storage.prototype.setItem = function (key: string, value: string) {
    setItem.call(this, key, value);
    if (this === window.localStorage) save(String(key), String(value));
  };
  Storage.prototype.removeItem = function (key: string) {
    removeItem.call(this, key);
    if (this === window.localStorage) save(String(key), null);
  };
  Storage.prototype.clear = function () {
    clear.call(this);
    if (this === window.localStorage) save(null, null);
  };
};

let hydration: Promise<void> | null = null;

/**
 * Fills localStorage from settings.json before the page reads it, then reports
 * its changes. Does nothing outside of the Tauri app.
 */
export const hydrateSettings = () => {
  hydration ??= (async () => {
    if (!window.electron?.saveTextFile) return;
    const values: Record<string, string> = await channelInvoke(
      ELECTRON_COMMANDS.UI_SETTINGS_GET,
    );
    localStorage.clear();
    for (const [key, value] of Object.entries(values ?? {})) {
      localStorage.setItem(key, value);
    }
    mirrorStorage();
    // Version 2 stored some GPU IDs without quotes (see user-settings-atom,
    // which ran before the values were here).
    const gpuId = localStorage.getItem("gpuId");
    if (gpuId && /^[\d,\s-]+$/.test(gpuId)) {
      localStorage.setItem("gpuId", JSON.stringify(gpuId));
    }
  })().catch(report);
  return hydration;
};
