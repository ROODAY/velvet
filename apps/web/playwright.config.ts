import { defineConfig, devices } from "@playwright/test";

// Screenshot baselines are generated on Windows; CI runs Linux, where fonts render differently, so the visual
// project runs on CI only when PRIO_VISUAL=1 (see e2e/visual.spec.ts).
const visual = !process.env.CI || process.env.PRIO_VISUAL === "1";

export default defineConfig({
  testDir: "e2e",
  // One baseline per screenshot name and project, whatever the platform.
  snapshotPathTemplate: "{testDir}/__screenshots__/{arg}{ext}",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"], ["html", { open: "never" }]],
  use: { baseURL: "http://127.0.0.1:4173", trace: "retain-on-failure" },
  webServer: {
    command: "npm run build && npm run preview -- --port 4173 --strictPort",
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
