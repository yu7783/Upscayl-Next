import { Head, Html, Main, NextScript } from "next/document";

/**
 * Content Security Policy of the packaged page, which is a file:// page. The
 * dev server needs eval and a websocket for reloading, so it gets none.
 */
const CONTENT_SECURITY_POLICY = [
  "default-src 'none'",
  "script-src 'self' file:",
  // React and the libraries set style attributes.
  "style-src 'self' file: 'unsafe-inline'",
  "font-src 'self' file: data:",
  // public: is the app's own protocol, https: the images in the news.
  "img-src 'self' file: data: blob: public: https:",
  "media-src 'self' file: blob:",
  // The news and the cloud waiting list (Firestore).
  "connect-src 'self' file: https://raw.githubusercontent.com https://firestore.googleapis.com",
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
