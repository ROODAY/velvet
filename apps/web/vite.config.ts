import react from "@vitejs/plugin-react";
import license from "rollup-plugin-license";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";
import { offlineFiles } from "./src/offline/files.ts";

const port = process.env.VELVET_SYNC_PORT ?? "8080";
const target = process.env.VELVET_SYNC_TARGET ?? `http://127.0.0.1:${port}`;

// The app's version is the server crate's (the release version of the whole repository).
const version = /^version = "([^"]+)"/m.exec(readFileSync(path.resolve(import.meta.dirname, "../../crates/velvet-server/Cargo.toml"), "utf8"))![1];

// The short commit: `VELVET_COMMIT` (the image build passes it), else git's, else `dev`.
function commit(): string {
  const given = process.env.VELVET_COMMIT?.trim();
  if (given) return given.slice(0, 7);
  try {
    return execFileSync("git", ["rev-parse", "--short=7", "HEAD"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim() || "dev";
  } catch {
    return "dev";
  }
}

// Same origin: the app's own `/sync` prefix reaches the sync server. No CORS.
const syncProxy = {
  "/sync": { target, changeOrigin: true, rewrite: (p: string) => p.replace(/^\/sync/, "") },
};

// The dev server needs inline scripts (React refresh) and a websocket; production does not.
const devCsp: Plugin = {
  name: "velvet-dev-csp",
  apply: "serve",
  transformIndexHtml: (html) =>
    html
      .replace("script-src 'self'", "script-src 'self' 'unsafe-inline'")
      .replace("connect-src 'self'", "connect-src 'self' ws:"),
};

// Writes sw.js, with this build's files.
const serviceWorker: Plugin = {
  name: "velvet-service-worker",
  apply: "build",
  enforce: "post",
  generateBundle(_, bundle) {
    const page = bundle["index.html"];
    if (page?.type !== "asset") this.error("no index.html to make sw.js for");
    const files = JSON.stringify(offlineFiles(Object.keys(bundle)));
    const build = createHash("sha256").update(page.source).update(files).digest("hex").slice(0, 12);
    const source = readFileSync(path.join(import.meta.dirname, "src/offline/sw.js"), "utf8").replace("__BUILD__", build).replace('["__FILES__"]', files);
    this.emitFile({ type: "asset", fileName: "sw.js", source });
  },
};

export default defineConfig({
  define: { __VELVET_VERSION__: JSON.stringify(version), __VELVET_COMMIT__: JSON.stringify(commit()) },
  plugins: [
    react(),
    devCsp,
    serviceWorker,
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
