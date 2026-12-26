import { defineConfig, devices } from "@playwright/test";

// Marketing screenshots (README and website), not a test: `npm run capture`. See e2e/marketing.capture.ts.
// Its own ports, so it never reuses a dev server or sync server that is already running for something else.
process.env.VELVET_SYNC_PORT ??= "8099";
const port = 4183;
process.env.VELVET_E2E_APP_PORT = String(port); // the fixtures open the app there (e2e/ports.ts)

export default defineConfig({
  testDir: "e2e",
  testMatch: "marketing.capture.ts",
  workers: 1,
  reporter: [["list"]],
  timeout: 120_000,
  use: { ...devices["Desktop Chrome"], baseURL: `http://127.0.0.1:${port}`, serviceWorkers: "block" },
  webServer: {
    command: `npm run build && npm run preview -- --port ${port} --strictPort`,
    // The e2e build: it installs the test hook the capture seeds data through.
    env: { VITE_E2E: "1" },
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
    timeout: 600_000,
  },
});
