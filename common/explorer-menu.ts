import { videoFormats } from "./video-formats";

/** Name of the registry keys. The uninstallers look for the same name. */
export const EXPLORER_MENU_KEY = "UpscaylNext";

const CLASSES = "HKEY_CURRENT_USER\\Software\\Classes";
const FILE_TYPES = ["png", "jpg", "jpeg", "jfif", "webp", "cbz", ...videoFormats];

export const explorerMenuKeys = (): string[] => [
  ...FILE_TYPES.map(
    (type) =>
      `${CLASSES}\\SystemFileAssociations\\.${type}\\shell\\${EXPLORER_MENU_KEY}`,
  ),
  `${CLASSES}\\Directory\\shell\\${EXPLORER_MENU_KEY}`,
];

const quote = (value: string) =>
  `"${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

/** Content of a .reg file that adds the entries, or removes them. */
export function buildExplorerMenuFile(
  entry: { exePath: string; label: string } | null,
): string {
  const lines = ["Windows Registry Editor Version 5.00", ""];
  for (const key of explorerMenuKeys()) {
    lines.push(`[-${key}]`, "");
    if (!entry) continue;
    lines.push(
      `[${key}]`,
      `@=${quote(entry.label)}`,
      `"Icon"=${quote(entry.exePath)}`,
      "",
      `[${key}\\command]`,
      `@=${quote(`"${entry.exePath}" "%1"`)}`,
      "",
    );
  }
  return lines.join("\r\n");
}

/**
 * Lines of uninstall.ps1 that remove what the app itself added to the system.
 * installer/install-files.js writes the same lines for new installations.
 */
export const UNINSTALL_CLEANUP = [
  "# Entries in the Explorer menu.",
  "$classes = 'HKCU:\\Software\\Classes'",
  'Get-ChildItem -LiteralPath "$classes\\SystemFileAssociations" | ForEach-Object {',
  `  Remove-Item -LiteralPath (Join-Path $_.PSPath 'shell\\${EXPLORER_MENU_KEY}') -Recurse -Force`,
  "}",
  `Remove-Item -LiteralPath "$classes\\Directory\\shell\\${EXPLORER_MENU_KEY}" -Recurse -Force`,
  "# FFmpeg that was downloaded by the app.",
  "Remove-Item -LiteralPath (Join-Path $env:APPDATA 'Upscayl-Next\\ffmpeg') -Recurse -Force",
];

/**
 * Add the cleanup to an uninstaller written by version 2.0.3 or older, which
 * an update inside the app leaves in place. Null when nothing has to change.
 */
export function upgradeUninstaller(script: string): string | null {
  const anchor = "# This script lies inside the folder";
  if (script.includes(UNINSTALL_CLEANUP[0]) || !script.includes(anchor)) {
    return null;
  }
  return script.replace(
    anchor,
    () => `${UNINSTALL_CLEANUP.join("\r\n")}\r\n${anchor}`,
  );
}
