import { shell } from "electron";
import fs from "fs";
import logit from "../utils/logit";

/** openPath() starts files with their program, so only folders may pass. */
const isFolder = (value: unknown): boolean => {
  try {
    return typeof value === "string" && fs.statSync(value).isDirectory();
  } catch {
    return false;
  }
};

const openFolder = async (event, payload) => {
  if (!isFolder(payload)) return;
  logit("📂 Opening Folder: ", payload);
  shell.openPath(payload);
};

export const openFileLocation = async (event, payload: string) => {
  if (!payload) return;
  logit("📂 Revealing File in Folder: ", payload);
  shell.showItemInFolder(payload);
};

export default openFolder;
