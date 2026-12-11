import { readFileSync } from "node:fs";
import path from "node:path";
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__prio!.call<CommandOutput>({ op: "exec", command: c }), command);
const syncNow = (page: Page) => page.evaluate(() => window.__prio!.call({ op: "sync" }));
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

test("rejected key shows error", async ({ freshPage: page }) => {
  await page.addInitScript(noShared);
  await openApp(page);
  await page.route("**/sync/**", (r) => r.fulfill({ status: 403, body: "" }));
  await syncNow(page);
  await expect(syncButton(page, "The server refused this device's sync.")).toBeVisible();
  const dialog = await openSettings(page);
  await expect(dialog.getByText("The server refused this device's sync.")).toBeVisible();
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
  const before = await page.evaluate(() => window.__prio!.call<{ open: unknown[] }>({ op: "listView", key: "MyTasks" }));
  const dialog = await openSettings(page);
  await dialog.getByLabel("Google Tasks export file").setInputFiles({ name: "other.json", mimeType: "application/json", buffer: Buffer.from("{}") });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByTestId("import-report")).toHaveCount(0);
  const after = await page.evaluate(() => window.__prio!.call<{ open: unknown[] }>({ op: "listView", key: "MyTasks" }));
  expect(after.open).toEqual(before.open);
  expect(await page.evaluate(() => window.__prio!.call<unknown[]>({ op: "lists" }))).toHaveLength(1);
});

test("export downloads json", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Exported task", details: "", when: null, deadline: null, starred: false, repeat: null } });
  const dialog = await openSettings(page);
  const [download] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("button", { name: "Export" }).click()]);
  expect(download.suggestedFilename()).toMatch(/^prio-export-\d{4}-\d{2}-\d{2}\.json$/);
  const file = await download.path();
  const text = readFileSync(file, "utf8");
  expect(() => JSON.parse(text)).not.toThrow();
  expect(text).toContain("Exported task");
});

test("qr renders", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  // Hidden until asked for.
  await expect(dialog.getByRole("textbox", { name: "Sync key" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Show key" }).click();
  await expect(dialog.getByRole("textbox", { name: "Sync key" })).toHaveValue(/^prio1:/);
  await expect(dialog.getByText("Save this key in your password manager. If you lose it and every device, your tasks can't be recovered.")).toBeVisible();
  // The server shows beside the key (and in the Server row above it).
  await expect(dialog.getByText(`Server: ${new URL("/sync", page.url()).href}`)).toHaveCount(2);
  const qr = dialog.getByRole("img", { name: "QR code to join this account" });
  await expect(qr).toBeVisible();
  await expect.poll(() => qr.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(50);
});

test("reminder time and theme are saved per device", async ({ freshPage: page }) => {
  await openApp(page);
  const dialog = await openSettings(page);
  await dialog.getByRole("combobox", { name: "Reminder time for date-only tasks" }).click();
  await page.getByRole("option", { name: "Off" }).click();
  await dialog.getByRole("combobox", { name: "Theme" }).click();
  await page.getByRole("option", { name: "Dark" }).click();
  const prefs = await page.evaluate(() => JSON.parse(localStorage.getItem("prio.prefs")!) as { reminderMinutes: number | null; theme: string });
  expect(prefs).toMatchObject({ reminderMinutes: null, theme: "dark" });
});

test("turn off sync returns to the local board and the same key turns it back on", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Keepers" } });
  const sidebar = page.getByRole("navigation", { name: "Sidebar" });
  await expect(sidebar.getByText("Keepers")).toBeVisible();
  const dialog = await openSettings(page);
  await dialog.getByRole("button", { name: "Show key" }).click();
  const key = await dialog.getByRole("textbox", { name: "Sync key" }).inputValue();

  await dialog.getByRole("button", { name: "Turn off sync on this device" }).click();
  const confirm = page.getByRole("dialog", { name: "Turn off sync on this device?" });
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  expect(await page.evaluate(() => window.__prio!.call({ op: "keyInfo" }))).not.toBeNull();

  await dialog.getByRole("button", { name: "Turn off sync on this device" }).click();
  await confirm.getByRole("button", { name: "Turn off sync" }).click();
  await expect(dialog.getByRole("button", { name: "Turn on sync" })).toBeVisible();
  expect(await page.evaluate(() => window.__prio!.call({ op: "keyInfo" }))).toBeNull();

  await dialog.getByRole("button", { name: "Turn on sync" }).click();
  await dialog.getByRole("button", { name: "Join with existing key" }).click();
  await dialog.getByRole("textbox", { name: "Sync key" }).fill(key);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(dialog.getByRole("button", { name: "Turn off sync on this device" })).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(sidebar.getByText("Keepers")).toBeVisible();
});

test("offline shows in the status with the shared engine worker", async ({ freshPage: page }) => {
  // This is the SharedWorker path (no noShared), which neither page.route nor setOffline reaches. So the stored key
  // names a server that refuses connections: the engine's own request fails the way a lost network does.
  await openApp(page, { paired: false });
  await page.evaluate(async () => {
    const prio = window.__prio!;
    const key = await prio.call<string>({ op: "generateKey" });
    const wire = JSON.parse(atob(key.slice("prio1:".length).replace(/-/g, "+").replace(/_/g, "/") + "=="));
    wire.u = "http://127.0.0.1:1/sync";
    const b64 = btoa(JSON.stringify(wire)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    await prio.call({ op: "setKey", key: `prio1:${b64}` });
  });
  await page.getByTestId("list-card").first().waitFor();
  await syncNow(page);
  await expect(syncButton(page, "Offline. Changes will sync when you're back online")).toBeVisible({ timeout: 15_000 });
  // Still usable offline.
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "While offline", details: "", when: null, deadline: null, starred: false, repeat: null } });
  await expect(page.getByTestId("task-title").filter({ hasText: "While offline" })).toBeVisible();
});
