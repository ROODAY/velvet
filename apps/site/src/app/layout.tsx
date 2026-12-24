import type { Metadata, Viewport } from "next";
import { Roboto } from "next/font/google";
import { AppRouterCacheProvider } from "@mui/material-nextjs/v16-appRouter";
import CssBaseline from "@mui/material/CssBaseline";
import InitColorSchemeScript from "@mui/material/InitColorSchemeScript";
import { ThemeProvider } from "@mui/material/styles";
import { theme } from "@/theme";

// Self-hosted at build time by next/font: visitors make no requests to a font service.
const roboto = Roboto({ weight: ["300", "400", "500", "700"], subsets: ["latin"], display: "swap", variable: "--font-roboto" });

const description =
  "A simple to-do app for your phone and browser that works with Taskwarrior. End-to-end encrypted sync. Self-hosted in minutes. Open source.";

export const metadata: Metadata = {
  metadataBase: new URL("https://velvettasks.app"),
  title: "Velvet: your tasks, your server",
  description,
  openGraph: { title: "Velvet: your tasks, your server", description, type: "website" },
};

export const viewport: Viewport = {
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#faf8fd" },
    { media: "(prefers-color-scheme: dark)", color: "#1f1f1f" },
  ],
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    // The colour-scheme class is added by InitColorSchemeScript before React hydrates.
    <html lang="en" className={roboto.variable} suppressHydrationWarning>
      <body>
        <InitColorSchemeScript attribute="class" defaultMode="system" />
        <AppRouterCacheProvider>
          <ThemeProvider theme={theme} defaultMode="system">
            <CssBaseline enableColorScheme />
            {children}
          </ThemeProvider>
        </AppRouterCacheProvider>
      </body>
    </html>
  );
}
