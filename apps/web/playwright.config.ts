import { defineConfig, devices } from "@playwright/test";
import { appUrlOf, syncPortOf, workers } from "./e2e/ports";

// Screenshot baselines are generated on Windows; other platforms render fonts differently. The visual project runs
// locally on Windows (outside CI), and anywhere else only with VELVET_VISUAL=1 (see e2e/visual.spec.ts).
const visual = (!process.env.CI && process.platform === "win32") || process.env.VELVET_VISUAL === "1";

export default defineConfig({
  testDir: "e2e",
  // One baseline per screenshot name and project, whatever the platform.
  snapshotPathTemplate: "{testDir}/__screenshots__/{arg}{ext}",
  // Tests of one file may run in parallel too. This also makes --shard (CI) divide the tests evenly, not whole files.
  fullyParallel: true,
  workers,
  retries: process.env.CI ? 1 : 0,
  // Signing in and syncing derive an encryption key, which is seconds of CPU on a busy CI runner. A wait ends as soon as
  // it is met, so these only bound a failure.
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  // The fixtures set each worker's baseURL (e2e/ports.ts).
  // Service workers are blocked: Playwright can't intercept the requests that go through one. offline.spec.ts allows them.
  use: { trace: "retain-on-failure", serviceWorkers: "block" },
  // Started one after the other, so the first one's build is there for the rest.
  webServer: Array.from({ length: workers }, (_, worker) => ({
    // CI builds the app once for all its runners (VELVET_E2E_PREBUILT=1: serve the dist/ that is there).
    command:
      (worker > 0 || process.env.VELVET_E2E_PREBUILT === "1" ? "" : "npm run build && ") +
      `npm run preview -- --port ${new URL(appUrlOf(worker)).port} --strictPort` +
      // Vite refuses a second preview of one project, in case it's a mistake. Here it isn't.
      (worker > 0 ? " --bypass-lock" : ""),
    // The e2e build only: it makes the worker honour the test-only `testNow` request.
    env: { VITE_E2E: "1", VELVET_SYNC_PORT: syncPortOf(worker) },
    url: appUrlOf(worker),
    reuseExistingServer: !process.env.CI,
    timeout: 600_000,
  })),
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] }, testIgnore: "visual.spec.ts" },
    { name: "firefox", use: { ...devices["Desktop Firefox"] }, testIgnore: "visual.spec.ts" },
    { name: "webkit", use: { ...devices["Desktop Safari"] }, testIgnore: "visual.spec.ts" },
    ...(visual ? [{ name: "visual", use: { ...devices["Desktop Chrome"] }, testMatch: "visual.spec.ts" }] : []),
  ],
});
