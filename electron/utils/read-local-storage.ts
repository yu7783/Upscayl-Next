import { getMainWindow } from "../main-window";

/** Read one of the renderer's settings. They are stored as JSON. */
export async function readLocalStorage(key: string): Promise<unknown> {
  const mainWindow = getMainWindow();
  if (!mainWindow || mainWindow.isDestroyed()) return null;
  try {
    const raw: string | null = await mainWindow.webContents.executeJavaScript(
      `localStorage.getItem(${JSON.stringify(key)})`,
      true,
    );
    return raw === null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
}
