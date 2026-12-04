import "@fontsource/roboto/300.css";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "@fontsource/roboto/700.css";
import "./assets/material-symbols.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { EngineProvider } from "./state/EngineProvider";
import { installTestHook } from "./testHook";

installTestHook();
// Ask the browser not to evict the tasks under storage pressure. Best effort: the answer and any error are ignored.
void Promise.resolve(navigator.storage?.persist?.()).catch(() => undefined);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <EngineProvider>
      <App />
    </EngineProvider>
  </StrictMode>,
);
