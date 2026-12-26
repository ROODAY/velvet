import "@fontsource/roboto/300.css";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "@fontsource/roboto/700.css";
import "./assets/material-symbols.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { getEngine } from "./engine/client";
import { EngineProvider } from "./state/EngineProvider";
import { keepDrafts } from "./tasks/drafts";
import { installTestHook } from "./testHook";

installTestHook();
keepDrafts(getEngine);
// Ask the browser not to evict the tasks under storage pressure. Best effort: the answer and any error are ignored.
void Promise.resolve(navigator.storage?.persist?.()).catch(() => undefined);
// The app's own files stay in the browser, so that it opens without the server (offline/sw.js). Not over plain http,
// where browsers have no service workers.
if (import.meta.env.PROD) window.addEventListener("load", () => void navigator.serviceWorker?.register("/sw.js").catch(() => undefined));

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <EngineProvider>
      <App />
    </EngineProvider>
  </StrictMode>,
);
