import { Head, Html, Main, NextScript } from "next/document";

/**
 * Content Security Policy of the packaged page: a file:// page in Electron,
 * http://tauri.localhost in Tauri. The dev server needs eval and a websocket
 * for reloading, so it gets none.
 */
const CONTENT_SECURITY_POLICY = [
  "default-src 'none'",
  "script-src 'self' file:",
  // React and the libraries set style attributes.
  "style-src 'self' file: 'unsafe-inline'",
  "font-src 'self' file: data:",
  // asset: is how Tauri serves files of the computer, https: the news images.
  "img-src 'self' file: data: blob: https: asset: http://asset.localhost",
  "media-src 'self' file: blob: asset: http://asset.localhost",
  // ipc: carries the calls of Tauri; the other one is the news.
  "connect-src 'self' file: ipc: http://ipc.localhost https://raw.githubusercontent.com",
  "base-uri 'self' file:",
  "form-action 'none'",
  "object-src 'none'",
  "frame-src 'none'",
].join("; ");

export default function Document() {
  return (
    <Html>
      <Head>
        {process.env.NODE_ENV === "production" && (
          <meta
            httpEquiv="Content-Security-Policy"
            content={CONTENT_SECURITY_POLICY}
          />
        )}
      </Head>
      <body>
        <Main />
        <NextScript />
      </body>
    </Html>
  );
}
