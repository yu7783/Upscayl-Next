import crypto from "crypto";
import fs from "fs";
import { IncomingMessage } from "http";
import https from "https";
import path from "path";
import { Transform } from "stream";
import { pipeline } from "stream/promises";

const MAX_REDIRECTS = 5;

const openDownload = (
  url: string,
  redirectsLeft: number,
  signal?: AbortSignal,
): Promise<IncomingMessage> =>
  new Promise((resolve, reject) => {
    if (!url.startsWith("https://")) {
      reject(new Error(`Refusing to download over an insecure link: ${url}`));
      return;
    }
    const request = https.get(
      url,
      { headers: { "User-Agent": "Upscayl-Next" }, signal },
      (response) => {
        const status = response.statusCode ?? 0;
        if (status === 200) {
          resolve(response);
          return;
        }
        response.resume();
        if (
          status >= 300 &&
          status < 400 &&
          response.headers.location &&
          redirectsLeft > 0
        ) {
          const next = new URL(response.headers.location, url).toString();
          openDownload(next, redirectsLeft - 1, signal).then(resolve, reject);
          return;
        }
        reject(new Error(`HTTP ${status} while downloading ${url}`));
      },
    );
    request.on("error", reject);
    request.setTimeout(60000, () => {
      request.destroy(new Error(`Timed out downloading ${url}`));
    });
  });

/**
 * Download `url` and only place it at `destPath` once its SHA-256 matches, so
 * an interrupted download is never mistaken for the finished file.
 */
export async function downloadFileWithRedirects(
  url: string,
  destPath: string,
  sha256: string,
  onProgress: (downloaded: number, total: number) => void,
  signal?: AbortSignal,
): Promise<void> {
  const tmpPath = `${destPath}.download.tmp`;
  try {
    const response = await openDownload(url, MAX_REDIRECTS, signal);
    const total = parseInt(response.headers["content-length"] || "0", 10) || 0;
    const hash = crypto.createHash("sha256");
    let downloaded = 0;
    // pipeline also rejects when the connection breaks half way.
    await pipeline(
      response,
      new Transform({
        transform(chunk: Buffer, _encoding, callback) {
          downloaded += chunk.length;
          hash.update(chunk);
          onProgress(downloaded, total);
          callback(null, chunk);
        },
      }),
      fs.createWriteStream(tmpPath),
      { signal },
    );
    if (hash.digest("hex") !== sha256) {
      throw new Error(
        `The downloaded file is damaged or was modified: ${path.basename(destPath)}. Please try again.`,
      );
    }
    fs.renameSync(tmpPath, destPath);
  } catch (error) {
    fs.rmSync(tmpPath, { force: true });
    throw error;
  }
}
