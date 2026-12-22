import { createTheme, type Theme } from "@mui/material/styles";

const fontFamily = '"Roboto", "Helvetica", "Arial", sans-serif';

/** The accent is the app icon's lavender in dark and the brand mark's deeper violet in light (lavender is too faint on white), on neutrals laid out like Google Tasks' light and dark themes. */
export function makeTheme(mode: "light" | "dark"): Theme {
  const dark = mode === "dark";
  const menuSurface = dark ? "rgb(40,42,44)" : "#ffffff";
  const dialogSurface = dark ? "rgb(30,31,32)" : "#ffffff";
  const fieldBg = dark ? "rgb(51,53,55)" : "#f1edf7";
  const fieldHover = dark ? "rgb(60,62,64)" : "#e9e3f2";
  return createTheme({
    palette: {
      mode,
      primary: { main: dark ? "#a78bfa" : "#7c3aed" },
      background: { default: dark ? "#1f1f1f" : "#faf8fd", paper: dark ? "#2b2b2b" : "#ffffff" },
      text: { primary: dark ? "#e3e3e3" : "#1f1f1f", secondary: dark ? "#c4c7c5" : "#444746" },
      divider: dark ? "#444746" : "#c4c7c5",
      // A light violet hover/selected row; dark keeps MUI's default.
      ...(dark ? {} : { action: { hover: "#f4f0f9" } }),
    },
    typography: { fontFamily },
    shape: { borderRadius: 12 },
    custom: {
      card: dark ? "#131313" : "#ffffff",
      navSelected: dark ? "#4c3d7a" : "#e9ddff",
      navSelectedText: dark ? "#e9ddff" : "#22005d",
      createButton: dark ? "rgb(55,57,59)" : "#efe9f6",
      neutralCheck: dark ? "rgb(196,199,197)" : "#444746",
      field: fieldBg,
      fieldHover,
      priority: dark ? { H: "#ff9b6b", M: "#7cb8ff", L: "#5fd0c0" } : { H: "#b93a0b", M: "#0b62bd", L: "#0f706a" },
    },
    components: {
      // Thin scrollbars, as Google Tasks has: an 8 px rounded thumb in the divider colour, no track or arrows. Chrome,
      // Edge and Safari style them with `::-webkit-scrollbar`, which Chrome ignores on an element that has
      // `scrollbar-width` or `scrollbar-color`; so the standard properties only where that selector isn't (Firefox).
      MuiCssBaseline: {
        styleOverrides: (t: Theme) => ({
          "*::-webkit-scrollbar": { width: 8, height: 8, background: "none" },
          "*::-webkit-scrollbar-thumb": { background: t.palette.divider, borderRadius: 4 },
          "*::-webkit-scrollbar-corner": { background: "none" },
          "@supports not selector(::-webkit-scrollbar)": { "*": { scrollbarWidth: "thin", scrollbarColor: `${t.palette.divider} transparent` } },
        }),
      },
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
    custom: { card: string; navSelected: string; navSelectedText: string; createButton: string; neutralCheck: string; field: string; fieldHover: string; priority: Record<string, string> };
  }
  interface ThemeOptions {
    custom?: { card: string; navSelected: string; navSelectedText: string; createButton: string; neutralCheck: string; field: string; fieldHover: string; priority: Record<string, string> };
  }
}
