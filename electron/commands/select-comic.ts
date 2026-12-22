import { dialog } from "electron";
import {
  savedBatchUpscaylFolderPath,
  setSavedBatchUpscaylFolderPath,
} from "../utils/config-variables";
import getDirectoryFromPath from "../../common/get-directory-from-path";

const selectComic = async (): Promise<string | null> => {
  const { canceled, filePaths } = await dialog.showOpenDialog({
    properties: ["openFile"],
    defaultPath: savedBatchUpscaylFolderPath,
    filters: [{ name: "CBZ", extensions: ["cbz"] }],
  });
  if (canceled || !filePaths[0]) return null;
  setSavedBatchUpscaylFolderPath(getDirectoryFromPath(filePaths[0]));
  return filePaths[0];
};

export default selectComic;
