import { readFileSync } from "node:fs";
import path from "node:path";
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import { expect, openApp, velvetAdmin, routeSync, signUp, syncTarget, test, writeSettings } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);
const syncNow = (page: Page) => page.evaluate(() => window.__velvet!.call({ op: "sync" }));
const syncButton = (page: Page, name: string | RegExp) => page.getByRole("button", { name });
const openSettings = async (page: Page) => {
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog).toBeVisible();
  return dialog;
};

// Playwright routes requests made by the page and its dedicated workers, not by a SharedWorker, so the tests that
// fail the sync server run the engine as a dedicated worker (the app's own fallback when SharedWorker is missing).
const noShared = () => {
  delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
};

test("sync status offline then recovers", async ({ freshPage: page }) => {
  await page.addInitScript(noShared);
  await openApp(page);
  await syncNow(page);
  await expect(syncButton(page, /^Synced /)).toBeVisible();
  await page.route("**/sync/**", (r) => r.abort());
  await syncNow(page);
  await expect(syncButton(page, "Offline. Changes will sync when you're back online")).toBeVisible();
  await page.unroute("**/sync/**");
  await syncNow(page);
  await expect(syncButton(page, /^Synced /)).toBeVisible();
});

test("a sync that fails for another reason says so, then recovers", async ({ freshPage: page }) => {
  await page.addInitScript(noShared);
  await openApp(page);
  await syncNow(page);
  await expect(syncButton(page, /^Synced /)).toBeVisible();
  // A proxy in front of the server answers with a page of its own.
  await page.route("**/sync/s/**", (r) => r.fulfill({ status: 200, contentType: "text/html", body: "<html>Sign in to the network</html>" }));
  await syncNow(page);
  await expect(syncButton(page, "Couldn't sync. Velvet will try again.")).toBeVisible();
  await page.unroute("**/sync/s/**");
  await syncNow(page);
  await expect(syncButton(page, /^Synced /)).toBeVisible();
});

test("a disabled account says so", async ({ freshPage: page, sharedServer }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with VELVET_SYNC_TARGET)");
  await openApp(page, { paired: false });
  const { email } = await signUp(page);
  await page.getByTestId("list-card").first().waitFor();
  await velvetAdmin(sharedServer.dataDir!, ["disable", email]);
  await syncNow(page);
  await expect(syncButton(page, "This account is disabled. Ask the server's operator.")).toBeVisible();
  const dialog = await openSettings(page);
  await expect(dialog.getByText("This account is disabled. Ask the server's operator.")).toBeVisible();
});

test("settings shows sync status and syncs now", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  await dialog.getByRole("button", { name: "Sync now" }).click();
  await expect(dialog.getByText(/^Synced /)).toBeVisible();
});

test("import synthetic takeout", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  await dialog.getByLabel("Google Tasks export file").setInputFiles(path.join(import.meta.dirname, "fixtures", "takeout.json"));
  await expect(dialog.getByTestId("import-report")).toHaveText("1 list created, 5 tasks created, 0 tasks updated, 1 skipped");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("navigation", { name: "Sidebar" }).getByText("Imported Extras")).toBeVisible();
  await expect(page.getByTestId("task-title").filter({ hasText: "Imported alpha" })).toBeVisible();
  await expect(page.getByTestId("task-title").filter({ hasText: "Imported delta" })).toBeVisible();
});

test("import shows an error for a bad file", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  await dialog.getByLabel("Google Tasks export file").setInputFiles({ name: "bad.json", mimeType: "application/json", buffer: Buffer.from("not json") });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByTestId("import-report")).toHaveCount(0);
});

test("importing json that is not a takeout shows an error and imports nothing", async ({ freshPage: page }) => {
  await openApp(page);
  const before = await page.evaluate(() => window.__velvet!.call<{ open: unknown[] }>({ op: "listView", key: "MyTasks" }));
  const dialog = await openSettings(page);
  await dialog.getByLabel("Google Tasks export file").setInputFiles({ name: "other.json", mimeType: "application/json", buffer: Buffer.from("{}") });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByTestId("import-report")).toHaveCount(0);
  const after = await page.evaluate(() => window.__velvet!.call<{ open: unknown[] }>({ op: "listView", key: "MyTasks" }));
  expect(after.open).toEqual(before.open);
  expect(await page.evaluate(() => window.__velvet!.call<unknown[]>({ op: "lists" }))).toHaveLength(1);
});

test("export downloads json", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Exported task", details: "", when: null, deadline: null, starred: false, repeat: null } });
  const dialog = await openSettings(page);
  const [download] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("button", { name: "Velvet backup" }).click()]);
  expect(download.suggestedFilename()).toMatch(/^velvet-export-\d{4}-\d{2}-\d{2}\.json$/);
  const file = await download.path();
  const text = readFileSync(file, "utf8");
  expect(() => JSON.parse(text)).not.toThrow();
  expect(text).toContain("Exported task");
});

test("Taskwarrior JSON exports and imports into a fresh profile with the counts shown", async ({ freshPage: page, browser }) => {
  await openApp(page);
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Carried task", details: "", when: null, deadline: null, starred: false, repeat: null } });
  const dialog = await openSettings(page);
  const [download] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("button", { name: "Taskwarrior JSON", exact: true }).click()]);
  expect(download.suggestedFilename()).toMatch(/^velvet-taskwarrior-\d{4}-\d{2}-\d{2}\.json$/);
  const text = readFileSync(await download.path(), "utf8");
  expect(text).toContain("Carried task");

  // A second, fresh profile (its own storage).
  const context = await browser.newContext();
  const other = await context.newPage();
  await openApp(other);
  const d2 = await openSettings(other);
  await d2.getByLabel("Taskwarrior export file").setInputFiles({ name: "tw.json", mimeType: "application/json", buffer: Buffer.from(text) });
  const preview = other.getByRole("dialog", { name: "Import Taskwarrior JSON" });
  await expect(preview.getByTestId("tw-preview")).toHaveText("1 new, 0 already here, 0 unreadable");
  await preview.getByRole("button", { name: "Import" }).click();
  await expect(d2.getByTestId("import-added")).toHaveText("Added 1 task");
  await other.keyboard.press("Escape");
  await expect(other.getByTestId("task-title").filter({ hasText: "Carried task" })).toBeVisible();

  // Importing the same file again finds nothing new: Import is off.
  const d3 = await openSettings(other);
  await d3.getByLabel("Taskwarrior export file").setInputFiles({ name: "tw.json", mimeType: "application/json", buffer: Buffer.from(text) });
  const again = other.getByRole("dialog", { name: "Import Taskwarrior JSON" });
  await expect(again.getByTestId("tw-preview")).toHaveText("0 new, 1 already here, 0 unreadable");
  await expect(again.getByRole("button", { name: "Import" })).toBeDisabled();
  await context.close();
});

test("reminder time and theme are saved per device", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  await dialog.getByRole("combobox", { name: "Reminder time for date-only tasks" }).click();
  await page.getByRole("option", { name: "Off" }).click();
  await dialog.getByRole("combobox", { name: "Theme" }).click();
  await page.getByRole("option", { name: "Dark" }).click();
  const prefs = await page.evaluate(() => JSON.parse(localStorage.getItem("velvet.prefs")!) as { reminderMinutes: number | null; theme: string });
  expect(prefs).toMatchObject({ reminderMinutes: null, theme: "dark" });
});

test("offline shows in the status with the shared engine worker", async ({ freshPage: page }) => {
  // This is the SharedWorker path (no noShared), which neither page.route nor setOffline reaches. So the account's
  // stored server is moved to an address that refuses connections: the engine's own request fails the way a lost
  // network does.
  await openApp(page);
  await writeSettings(page, { server: "http://127.0.0.1:1/sync" });
  await syncNow(page);
  await expect(syncButton(page, "Offline. Changes will sync when you're back online")).toBeVisible({ timeout: 15_000 });
  // Still usable offline.
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "While offline", details: "", when: null, deadline: null, starred: false, repeat: null } });
  await expect(page.getByTestId("task-title").filter({ hasText: "While offline" })).toBeVisible();
});

test("settings About shows the version, build and the server's version", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  const about = dialog.getByRole("region", { name: "About" });
  const cargo = readFileSync(path.resolve(import.meta.dirname, "../../../crates/velvet-server/Cargo.toml"), "utf8");
  const version = /^version = "([^"]+)"/m.exec(cargo)![1];
  await expect(about.getByText("Version", { exact: true })).toBeVisible();
  await expect(about.getByText(version, { exact: true }).first()).toBeVisible();
  await expect(about.getByText(/^([0-9a-f]{7}|dev)$/)).toBeVisible();
  // The server row appears once the server's info arrives (the test server is this checkout's build, so the same version).
  await expect(about.getByText("Server", { exact: true })).toBeVisible();
  await expect(about.getByText("Source code")).toBeVisible();
});

test("a dot on Settings says the server's version differs, and Settings says which to update", async ({ freshPage: page }) => {
  // Routed, so the engine is a dedicated worker whose requests the test can answer.
  let version: string | null = null;
  await routeSync(page, syncTarget);
  await page.route("**/sync/**/info", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...((await response.json()) as object), ...(version && { version }) } });
  });
  await openApp(page);
  const dot = page.getByTestId("settings-dot").locator(".MuiBadge-dot");
  const dialog = await openSettings(page);
  const about = dialog.getByRole("region", { name: "About" });
  await expect(about.getByText("Server", { exact: true })).toBeVisible();
  await expect(about.getByText("different versions")).toHaveCount(0);
  await expect(dot).toHaveClass(/MuiBadge-invisible/);
  // The server was updated; the next start finds out, before Settings is opened.
  version = "999.0.0";
  await page.reload();
  await expect(dot).not.toHaveClass(/MuiBadge-invisible/);
  await page.getByRole("button", { name: "Settings (app and server versions differ)" }).click();
  await expect(about.getByText("999.0.0")).toBeVisible();
  await expect(about.getByText(/different versions.*Reload this page/)).toBeVisible();
});
