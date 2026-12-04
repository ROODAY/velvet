import "@fontsource/roboto/300.css";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "@fontsource/roboto/700.css";
import "@fontsource-variable/material-symbols-outlined";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { CssBaseline, ThemeProvider } from "@mui/material";
import { App } from "./App";
import { EngineProvider } from "./state/EngineProvider";
import { installTestHook } from "./testHook";
import { theme } from "./theme";

installTestHook();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <EngineProvider>
        <App />
      </EngineProvider>
    </ThemeProvider>
  </StrictMode>,
);
