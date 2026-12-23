import { spawnSync } from "child_process";
import fs from "fs";
import path from "path";
import { app } from "electron";
import isDev from "electron-is-dev";
import { findExecutable } from "./find-executable";
import logit from "./logit";

/**
 * Root folder of the native Python backend.
 *
 * In development this is the `native/` folder in the repository. Packaged
 * builds copy the same folder next to app.asar through electron-builder's
 * extraResources, so Python can import it like a normal directory.
 */
export const nativeBackendRoot = isDev
  ? path.join(app.getAppPath(), "native")
  : path.join(process.resourcesPath, "native");

/** Python entry point. Invoked as `python __main__.py <upscayl-bin args>`. */
export const nativeBackendEntry = path.join(
  nativeBackendRoot,
  "upscayl_native",
  "__main__.py",
);

/**
 * Where native/setup.ps1 puts the virtual environment: next to the backend, or
 * in LOCALAPPDATA when that folder is protected (Program Files). Last comes the
 * userData folder that earlier documentation told people to use.
 */
const venvCandidates = () => {
  const python =
    process.platform === "win32"
      ? ["Scripts", "python.exe"]
      : ["bin", "python"];
  const venvs = [path.join(nativeBackendRoot, ".venv")];
  if (process.platform === "win32" && process.env.LOCALAPPDATA) {
    venvs.push(
      path.join(process.env.LOCALAPPDATA, "Upscayl-Next", "native", ".venv"),
    );
  }
  venvs.push(path.join(app.getPath("userData"), "native-backend", "venv"));
  return venvs.map((venv) => path.join(venv, ...python));
};

const commandIsAvailable = (command: string): boolean => {
  try {
    const result = spawnSync(command, ["--version"], {
      encoding: "utf8",
      timeout: 10000,
      windowsHide: true,
    });
    return result.status === 0;
  } catch {
    return false;
  }
};

/**
 * Resolve the Python executable used by the native backend.
 *
 * Order:
 * 1. UPSCAYL_PYTHON environment variable (path or command name).
 * 2. The virtual environment created by native/setup.ps1.
 * 3. python on PATH (python3 first on macOS/Linux).
 *
 * Always an absolute path: a bare name could start a program from the current
 * folder. Returns null when no interpreter is available, so callers can show
 * an actionable error instead of a cryptic spawn failure.
 */
export function getPythonExecutable(): string | null {
  const explicit = process.env.UPSCAYL_PYTHON?.trim();
  if (explicit) {
    const found = findExecutable(explicit);
    if (found) return found;
    logit("⚠️ UPSCAYL_PYTHON is set but not executable: ", explicit);
  }

  for (const candidate of venvCandidates()) {
    if (fs.existsSync(candidate)) return candidate;
  }

  const commands =
    process.platform === "win32" ? ["python", "py"] : ["python3", "python"];
  for (const command of commands) {
    const found = findExecutable(command);
    // The Microsoft Store alias exists but does not run Python.
    if (found && commandIsAvailable(found)) return found;
  }

  return null;
}

export function nativeBackendExists(): boolean {
  return fs.existsSync(nativeBackendEntry);
}

export const NATIVE_BACKEND_MISSING_MESSAGE =
  "The AI backend for HAT/DAT/SUPIR and PyTorch/ONNX models is not installed. " +
  "On Windows, run “Upscayl-Next - Set up AI backend” from the Start menu. " +
  "From the source code, run `npm run native:setup`. See native/README.md.";
