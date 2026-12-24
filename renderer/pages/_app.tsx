// First: it installs window.electron inside the Tauri app.
import { hydrateSettings } from "@/lib/bridge";
import "../styles/globals.css";
import { useEffect, useState } from "react";
import UpscaylSVGLogo from "@/components/icons/upscayl-logo-svg";
import Head from "next/head";
import { AppProps } from "next/app";
import { Provider } from "jotai";
import "react-tooltip/dist/react-tooltip.css";
import { Toaster } from "@/components/ui/toaster";
import { Tooltip } from "react-tooltip";

const MyApp = ({ Component, pageProps }: AppProps) => {
  // The saved settings must be in localStorage before anything reads them.
  const [hydrated, setHydrated] = useState(false);
  useEffect(() => {
    hydrateSettings().finally(() => setHydrated(true));
  }, []);

  return (
    <>
      <Head>
        <title>Upscayl-Next</title>
      </Head>
      <base href="./" />

      <Provider>
        {hydrated ? (
          <Component {...pageProps} data-theme="upscayl" />
        ) : (
          <UpscaylSVGLogo className="absolute left-1/2 top-1/2 w-36 -translate-x-1/2 -translate-y-1/2 animate-pulse" />
        )}
        <Toaster />
        <Tooltip
          className="z-[999] max-w-sm break-words !bg-secondary"
          id="tooltip"
        />
      </Provider>
    </>
  );
};

export default MyApp;
