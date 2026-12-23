import fs from "fs";
import path from "path";

// No Electron imports: the command line mode uses this too.

/**
 * Windows looks into the current directory before PATH when a tool is started
 * by its bare name, so a file planted next to an opened image would run. Every
 * tool is therefore started through an absolute path.
 */
const isWindows = () => process.platform === "win32";

/** A drive or a network share. "\tool" alone would depend on the current drive. */
const isFullPath = (value: string) =>
  isWindows() ? /^([a-z]:[\\/]|[\\/]{2})/i.test(value) : path.isAbsolute(value);

const isFile = (file: string): boolean => {
  try {
    return fs.statSync(file).isFile();
  } catch {
    // The "app execution aliases" of the Microsoft Store cannot be stat'ed.
    if (!isWindows()) return false;
    try {
      const stat = fs.lstatSync(file);
      return stat.isFile() || stat.isSymbolicLink();
    } catch {
      return false;
    }
  }
};

const isRunnable = (file: string): boolean => {
  if (!isFile(file)) return false;
  if (isWindows()) return true;
  try {
    fs.accessSync(file, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
};

/** Absolute path of a program in PATH, or null. Never looks in the cwd. */
export function findExecutable(name: string): string | null {
  if (!name) return null;
  if (isFullPath(name)) return isFile(name) ? name : null;
  if (/[\\/]/.test(name)) return null;

  const file = isWindows() && !/\.exe$/i.test(name) ? `${name}.exe` : name;
  for (const entry of (process.env.PATH ?? "").split(path.delimiter)) {
    const directory = entry.trim().replace(/^"(.*)"$/, "$1");
    if (!isFullPath(directory)) continue;
    const candidate = path.join(directory, file);
    if (isRunnable(candidate)) return candidate;
  }
  return null;
}

/** A tool that ships with Windows, for example "taskkill.exe". */
export function systemTool(name: string): string {
  return path.win32.join(
    process.env.SystemRoot || "C:\\Windows",
    "System32",
    name,
  );
}
