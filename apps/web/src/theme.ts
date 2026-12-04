import { createTheme, type Theme } from "@mui/material/styles";

const fontFamily = '"Roboto", "Helvetica", "Arial", sans-serif';

/** Dark approximates Google Tasks' dark theme; light is the matching Google-like light palette. */
export function makeTheme(mode: "light" | "dark"): Theme {
  const dark = mode === "dark";
  return createTheme({
    palette: {
      mode,
      primary: { main: dark ? "#a8c7fa" : "#0b57d0" },
      background: { default: dark ? "#1f1f1f" : "#f8fafd", paper: dark ? "#2b2b2b" : "#ffffff" },
      text: { primary: dark ? "#e3e3e3" : "#1f1f1f", secondary: dark ? "#c4c7c5" : "#444746" },
      divider: dark ? "#444746" : "#c4c7c5",
    },
    typography: { fontFamily },
    shape: { borderRadius: 12 },
    custom: {
      card: dark ? "#131313" : "#ffffff",
      navSelected: dark ? "#004a77" : "#d3e3fd",
      navSelectedText: dark ? "#c2e7ff" : "#001d35",
    },
  });
}

declare module "@mui/material/styles" {
  interface Theme {
    custom: { card: string; navSelected: string; navSelectedText: string };
  }
  interface ThemeOptions {
    custom?: { card: string; navSelected: string; navSelectedText: string };
  }
}
