import { defineConfig, devices } from "@playwright/test";

// Screenshot baselines are generated on Windows; other platforms render fonts differently. The visual project runs
// locally on Windows (outside CI), and anywhere else only with VELVET_VISUAL=1 (see e2e/visual.spec.ts).
const visual = (!process.env.CI && process.platform === "win32") || process.env.VELVET_VISUAL === "1";

export default defineConfig({
  testDir: "e2e",
  // One baseline per screenshot name and project, whatever the platform.
  snapshotPathTemplate: "{testDir}/__screenshots__/{arg}{ext}",
  // One worker, so nothing runs in parallel here. This makes --shard (CI) divide the tests evenly, not whole files.
  fullyParallel: true,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"], ["html", { open: "never" }]],
  use: { baseURL: "http://127.0.0.1:4173", trace: "retain-on-failure" },
  webServer: {
    // CI builds the app once for all its runners (VELVET_E2E_PREBUILT=1: serve the dist/ that is there).
    command:
      (process.env.VELVET_E2E_PREBUILT === "1" ? "" : "npm run build && ") + "npm run preview -- --port 4173 --strictPort",
    // The e2e build only: it makes the worker honour the test-only `testNow` request.
    env: { VITE_E2E: "1" },
    url: "http://127.0.0.1:4173",
    reuseExistingServer: !process.env.CI,
    timeout: 600_000,
  },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] }, testIgnore: "visual.spec.ts" },
    { name: "firefox", use: { ...devices["Desktop Firefox"] }, testIgnore: "visual.spec.ts" },
    { name: "webkit", use: { ...devices["Desktop Safari"] }, testIgnore: "visual.spec.ts" },
    ...(visual ? [{ name: "visual", use: { ...devices["Desktop Chrome"] }, testMatch: "visual.spec.ts" }] : []),
  ],
});
