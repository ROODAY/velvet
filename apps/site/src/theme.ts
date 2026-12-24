"use client";
import { createTheme } from "@mui/material/styles";

// Colours, type and shape copied from the app's theme: apps/web/src/theme.ts.
// Keep the palette and component feel in step with it; the site may use bigger type and spacing.
const fontFamily = 'var(--font-roboto), "Roboto", "Helvetica", "Arial", sans-serif';

type Custom = { card: string; navSelected: string; navSelectedText: string; createButton: string; neutralCheck: string; field: string; fieldHover: string };

const light: Custom = {
  card: "#ffffff",
  navSelected: "#e9ddff",
  navSelectedText: "#22005d",
  createButton: "#efe9f6",
  neutralCheck: "#444746",
  field: "#f1edf7",
  fieldHover: "#e9e3f2",
};
const dark: Custom = {
  card: "#131313",
  navSelected: "#4c3d7a",
  navSelectedText: "#e9ddff",
  createButton: "rgb(55,57,59)",
  neutralCheck: "rgb(196,199,197)",
  field: "rgb(51,53,55)",
  fieldHover: "rgb(60,62,64)",
};

export const theme = createTheme({
  // CSS variables and a class on <html> (set before paint by InitColorSchemeScript), so a static
  // page never flashes the wrong scheme.
  cssVariables: { colorSchemeSelector: "class" },
  colorSchemes: {
    light: {
      palette: {
        primary: { main: "#7c3aed" },
        background: { default: "#faf8fd", paper: "#ffffff" },
        text: { primary: "#1f1f1f", secondary: "#444746" },
        divider: "#c4c7c5",
        action: { hover: "#f4f0f9" },
        custom: light,
      },
    },
    dark: {
      palette: {
        primary: { main: "#a78bfa" },
        background: { default: "#1f1f1f", paper: "#2b2b2b" },
        text: { primary: "#e3e3e3", secondary: "#c4c7c5" },
        divider: "#444746",
        custom: dark,
      },
    },
  },
  typography: { fontFamily },
  shape: { borderRadius: 12 },
  components: {
    MuiButton: { styleOverrides: { root: { textTransform: "none" } } },
    // No dark-mode elevation overlay: surfaces are explicit colours.
    MuiPaper: { styleOverrides: { root: { backgroundImage: "none" } } },
    MuiMenu: {
      styleOverrides: {
        paper: ({ theme }) => ({
          backgroundColor: "#ffffff",
          boxShadow: "0 2px 8px rgba(0,0,0,0.2)",
          ...theme.applyStyles("dark", { backgroundColor: "rgb(40,42,44)", boxShadow: "0 4px 12px rgba(0,0,0,0.5)" }),
        }),
      },
    },
    MuiPopover: {
      styleOverrides: {
        paper: ({ theme }) => ({
          backgroundColor: "#ffffff",
          boxShadow: "0 2px 8px rgba(0,0,0,0.2)",
          ...theme.applyStyles("dark", { backgroundColor: "rgb(40,42,44)", boxShadow: "0 4px 12px rgba(0,0,0,0.5)" }),
        }),
      },
    },
  },
});

declare module "@mui/material/styles" {
  interface Palette {
    custom: Custom;
  }
  interface PaletteOptions {
    custom?: Custom;
  }
}
