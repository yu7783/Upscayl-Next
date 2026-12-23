import { getMainWindow } from "../main-window";
import logit from "../utils/logit";
import fs from "fs";
import path from "path";
import { ELECTRON_COMMANDS } from "../../common/electron-commands";
import { ImageFormat } from "../types/types";
import { imageFormats } from "../../common/image-formats";

interface IClipboardFileParameters {
  name: string;
  path: string;
  extension: ImageFormat;
  size: number;
  type: string;
  encodedBuffer: string;
}

const isImageFormatValid = (format: string): format is ImageFormat => {
  return [...imageFormats, "jfif"].includes(format);
};

/** The name of the clipboard entry, reduced to one harmless file name. */
const toFileName = (name: string): string =>
  path.win32
    .basename(name)
    // ":" would write into a hidden stream of another file on NTFS.
    .replace(/[<>:"|?*\x00-\x1f]/g, "_")
    .replace(/[. ]+$/, "");

/** Writes a new file and never replaces one the user already has. */
const createTempFileFromClipboard = async (
  directory: string,
  fileName: string,
  encodedBuffer: string,
): Promise<string> => {
  const buffer = Buffer.from(encodedBuffer, "base64");
  const { name, ext } = path.parse(fileName);

  for (let attempt = 1; attempt <= 1000; attempt += 1) {
    const suffix = attempt === 1 ? "" : `-${attempt}`;
    const filePath = path.join(directory, `${name}${suffix}${ext}`);
    try {
      await fs.promises.writeFile(filePath, buffer, { flag: "wx" });
      return filePath;
    } catch (error: any) {
      if (error?.code !== "EEXIST") throw error;
    }
  }
  throw new Error("Could not find a free file name for the pasted image.");
};

const pasteImage = async (
  event: Electron.IpcMainEvent,
  file: IClipboardFileParameters,
) => {
  const mainWindow = getMainWindow();
  if (!mainWindow) return;
  if (typeof file?.name !== "string" || !file.encodedBuffer) return;
  const send = (command: string, data: string) => {
    if (!mainWindow.isDestroyed()) mainWindow.webContents.send(command, data);
  };

  const fileName = toFileName(file.name);
  // The declared type says nothing about the file that would be written.
  if (!isImageFormatValid(path.extname(fileName).slice(1).toLowerCase())) {
    send(
      ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_ERROR,
      "Unsupported Image Format",
    );
    return;
  }

  try {
    if (!path.isAbsolute(file.path) || !fs.statSync(file.path).isDirectory()) {
      throw new Error(`The output path is not a valid folder: ${file.path}`);
    }
    send(
      ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_SUCCESS,
      await createTempFileFromClipboard(
        file.path,
        fileName,
        file.encodedBuffer,
      ),
    );
  } catch (error: any) {
    logit(error.message);
    send(ELECTRON_COMMANDS.PASTE_IMAGE_SAVE_ERROR, error.message);
  }
};

export default pasteImage;
