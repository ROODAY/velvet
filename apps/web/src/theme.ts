import { createTheme, type Theme } from "@mui/material/styles";

const fontFamily = '"Roboto", "Helvetica", "Arial", sans-serif';

/** Dark follows Google Tasks' dark theme; light follows the Tasks panel in Gmail (light), the same Material 3 colours. */
export function makeTheme(mode: "light" | "dark"): Theme {
  const dark = mode === "dark";
  const menuSurface = dark ? "rgb(40,42,44)" : "#ffffff";
  const dialogSurface = dark ? "rgb(30,31,32)" : "#ffffff";
  const fieldBg = dark ? "rgb(51,53,55)" : "#edf1f7";
  const fieldHover = dark ? "rgb(60,62,64)" : "#e3e9f2";
  return createTheme({
    palette: {
      mode,
      primary: { main: dark ? "#a8c7fa" : "#0b57d0" },
      background: { default: dark ? "#1f1f1f" : "#f8fafd", paper: dark ? "#2b2b2b" : "#ffffff" },
      text: { primary: dark ? "#e3e3e3" : "#1f1f1f", secondary: dark ? "#c4c7c5" : "#444746" },
      divider: dark ? "#444746" : "#c4c7c5",
      // Google's light hover/selected row colour (Tasks panel in Gmail); dark keeps MUI's default.
      ...(dark ? {} : { action: { hover: "#f0f4f9" } }),
    },
    typography: { fontFamily },
    shape: { borderRadius: 12 },
    custom: {
      card: dark ? "#131313" : "#ffffff",
      navSelected: dark ? "#004a77" : "#d3e3fd",
      navSelectedText: dark ? "#c2e7ff" : "#001d35",
      createButton: dark ? "rgb(55,57,59)" : "#e9eef6",
      neutralCheck: dark ? "rgb(196,199,197)" : "#444746",
      field: fieldBg,
      fieldHover,
    },
    components: {
      MuiButton: { styleOverrides: { root: { textTransform: "none" } } },
      // No dark-mode elevation overlay: surfaces are explicit colours.
      MuiPaper: { styleOverrides: { root: { backgroundImage: "none" } } },
      MuiMenu: { styleOverrides: { paper: { backgroundColor: menuSurface, boxShadow: dark ? "0 4px 12px rgba(0,0,0,0.5)" : "0 2px 8px rgba(0,0,0,0.2)" } } },
      MuiPopover: { styleOverrides: { paper: { backgroundColor: menuSurface, boxShadow: dark ? "0 4px 12px rgba(0,0,0,0.5)" : "0 2px 8px rgba(0,0,0,0.2)" } } },
      MuiAutocomplete: { styleOverrides: { paper: { backgroundColor: menuSurface } } },
      MuiDialog: {
        styleOverrides: {
          paper: { backgroundColor: dialogSurface, boxShadow: dark ? "0 8px 24px rgba(0,0,0,0.6)" : "0 4px 16px rgba(0,0,0,0.2)" },
        },
      },
      MuiBackdrop: { styleOverrides: { root: { "&:not(.MuiBackdrop-invisible)": { backgroundColor: dark ? "rgba(0,0,0,0.65)" : "rgba(0,0,0,0.4)" } } } },
      MuiFilledInput: {
        defaultProps: { disableUnderline: true },
        styleOverrides: {
          root: {
            backgroundColor: fieldBg,
            borderRadius: 4,
            "&:hover": { backgroundColor: fieldHover },
            "&.Mui-focused": { backgroundColor: fieldBg },
            "&.Mui-disabled": { backgroundColor: fieldBg },
          },
        },
      },
    },
  });
}

declare module "@mui/material/styles" {
  interface Theme {
    custom: { card: string; navSelected: string; navSelectedText: string; createButton: string; neutralCheck: string; field: string; fieldHover: string };
  }
  interface ThemeOptions {
    custom?: { card: string; navSelected: string; navSelectedText: string; createButton: string; neutralCheck: string; field: string; fieldHover: string };
  }
}
