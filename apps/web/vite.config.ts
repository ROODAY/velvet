import react from "@vitejs/plugin-react";
import license from "rollup-plugin-license";
import path from "node:path";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const port = process.env.PRIO_SYNC_PORT ?? "8080";
const target = process.env.PRIO_SYNC_TARGET ?? `http://127.0.0.1:${port}`;

// Same origin: the app's own `/sync` prefix reaches the sync server. No CORS.
const syncProxy = {
  "/sync": { target, changeOrigin: true, rewrite: (p: string) => p.replace(/^\/sync/, "") },
};

// The dev server needs inline scripts (React refresh) and a websocket; production does not.
const devCsp: Plugin = {
  name: "prio-dev-csp",
  apply: "serve",
  transformIndexHtml: (html) =>
    html
      .replace("script-src 'self'", "script-src 'self' 'unsafe-inline'")
      .replace("connect-src 'self'", "connect-src 'self' ws:"),
};

export default defineConfig({
  plugins: [
    react(),
    devCsp,
    // Third-party JavaScript notices for the bundle, served next to the app (linked from Settings > About).
    {
      ...license({
        thirdParty: {
          output: { file: path.join(import.meta.dirname, "dist", "licenses-npm.txt") },
        },
      }),
      apply: "build",
    },
  ],
  worker: { format: "es" },
  // The CSP has no data: in font-src, so never inline assets.
  build: { assetsInlineLimit: 0, target: "es2022" },
  server: { proxy: syncProxy },
  preview: { host: "127.0.0.1", proxy: syncProxy },
  test: { include: ["src/**/*.test.ts"] },
});
