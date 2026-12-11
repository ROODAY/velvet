import type { Browser, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import { expect, openApp, test } from "./fixtures";

const addTaskCmd = (title: string): Command => ({ AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
const add = (page: Page, title: string) => page.evaluate((c) => window.__prio!.call({ op: "exec", command: c }), addTaskCmd(title));
const syncNow = (page: Page) => page.evaluate(() => window.__prio!.call({ op: "sync" }));
const deviceMode = (page: Page) => page.evaluate(() => window.__prio!.call<string>({ op: "deviceMode" }));
const title = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });
const syncButton = (page: Page) => page.getByRole("button", { name: /sync/i });

// Playwright sees the requests of the page and of a dedicated worker, not of a SharedWorker.
const noShared = () => {
  delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
};

async function newPage(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (e) => console.log("[pageerror]", e.message));
  return page;
}

/** A synced device (its own key) holding one task; returns its key. */
async function syncedDevice(page: Page, task: string): Promise<string> {
  await openApp(page, { legacyKey: true });
  await add(page, task);
  await syncNow(page);
  return page.evaluate(() => window.__prio!.call<string>({ op: "showKey" }));
}

/** A local-only device holding one task. */
async function localDevice(page: Page, task: string): Promise<void> {
  await openApp(page, { paired: false });
  await page.getByRole("button", { name: "Use on this device only" }).click();
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  await add(page, task);
  await expect(title(page, task)).toBeVisible();
}

/** Opens Join from Settings (the device is local) and starts the join of `key`. */
async function joinFromSettings(page: Page, key: string) {
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Turn on sync" }).click();
  await dialog.getByRole("button", { name: "Join with existing key" }).click();
  await dialog.getByRole("textbox", { name: "Sync key" }).fill(key);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
}

const question = (page: Page) => page.getByRole("dialog", { name: "This key already has tasks. What should happen to the tasks on this device?" });

test("local only makes no sync requests", async ({ freshPage: page }) => {
  test.setTimeout(150_000);
  await page.addInitScript(noShared);
  await localDevice(page, "Only here");
  // From the choice on (the welcome screen asks the server what it offers before that).
  const requests: string[] = [];
  page.on("request", (r) => requests.push(r.url()));
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await page.evaluate(() => window.__prio!.call({ op: "poke", reason: "focus" }));
  await page.evaluate(() => window.__prio!.call({ op: "sync" }));
  await add(page, "Another one");
  await page.waitForTimeout(65_000); // past the worker's 60 s timer
  await page.reload();
  await expect(title(page, "Only here")).toBeVisible();
  expect(requests.filter((u) => u.includes("/sync"))).toEqual([]);
  await expect(syncButton(page)).toHaveCount(0);
  expect(await deviceMode(page)).toBe("local");
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("turn on sync with a new key uploads", async ({ freshPage: page, browser }) => {
  await localDevice(page, "Made offline");
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Turn on sync" }).click();
  await dialog.getByRole("button", { name: "Create new key" }).click();
  const field = dialog.getByRole("textbox", { name: "Sync key" });
  await expect(field).toHaveValue(/^prio1:/);
  const key = await field.inputValue();
  await dialog.getByRole("checkbox", { name: "I've saved it" }).check();
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect(dialog.getByRole("button", { name: "Turn off sync on this device" })).toBeVisible();
  expect(await deviceMode(page)).toBe("synced");

  const other = await newPage(browser);
  await openApp(other, { paired: false });
  await other.getByRole("button", { name: "Join with existing key" }).click();
  await other.getByRole("textbox", { name: "Sync key" }).fill(key);
  await other.getByRole("button", { name: "Join", exact: true }).click();
  await expect(title(other, "Made offline")).toBeVisible({ timeout: 15_000 });
  await other.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("join with data on both sides asks, and merge keeps both", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await localDevice(b, "Task B");
  await joinFromSettings(b, key);
  const q = question(b);
  await expect(q).toBeVisible();
  await expect(q.getByText("Keep both. Lists with the same name are combined.")).toBeVisible();
  await expect(q.getByText("Replace the tasks on the server with this device's. Your other devices will lose their tasks the next time they sync.")).toBeVisible();
  await expect(q.getByText("Remove this device's tasks and use the ones from the server.")).toBeVisible();
  await expect(q.getByRole("radio", { name: /^Merge/ })).toBeChecked();
  await q.getByRole("button", { name: "Continue" }).click();
  await expect(title(b, "Task A")).toBeVisible({ timeout: 15_000 });
  await expect(title(b, "Task B")).toBeVisible();
  expect(await deviceMode(b)).toBe("synced");
  await b.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("join: keep the server's tasks", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await localDevice(b, "Task B");
  await joinFromSettings(b, key);
  const q = question(b);
  await q.getByRole("radio", { name: /^Keep the server's tasks/ }).check();
  await q.getByRole("button", { name: "Continue" }).click();
  await expect(title(b, "Task A")).toBeVisible({ timeout: 15_000 });
  await expect(title(b, "Task B")).toHaveCount(0);
  await b.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("join: keep this device's tasks needs a second confirmation", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await localDevice(b, "Task B");
  await joinFromSettings(b, key);
  const q = question(b);
  await q.getByRole("radio", { name: /^Keep this device's tasks/ }).check();
  await q.getByRole("button", { name: "Continue" }).click();
  const confirm = b.getByRole("dialog", { name: "Replace the tasks on the server?" });
  await expect(confirm).toBeVisible();
  // Backing out of the confirmation stores nothing.
  await confirm.getByRole("button", { name: "Cancel" }).click();
  expect(await deviceMode(b)).toBe("local");
  await expect(q).toBeVisible();
  await q.getByRole("button", { name: "Continue" }).click();
  await confirm.getByRole("button", { name: "Replace server tasks" }).click();
  await expect(b.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Turn off sync on this device" })).toBeVisible({ timeout: 15_000 });
  await b.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
  await expect(title(b, "Task B")).toBeVisible();
  await expect(title(b, "Task A")).toHaveCount(0);
  // A loses its task at its next sync.
  await syncNow(a);
  await expect(title(a, "Task A")).toHaveCount(0);
  await expect(title(a, "Task B")).toBeVisible();
  await b.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("join: cancel stores no key and the device stays local", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await localDevice(b, "Task B");
  await joinFromSettings(b, key);
  const q = question(b);
  await q.getByRole("button", { name: "Cancel" }).click();
  await expect(q).toBeHidden();
  expect(await deviceMode(b)).toBe("local");
  expect(await b.evaluate(() => window.__prio!.call({ op: "keyInfo" }))).toBeNull();
  await b.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
  await expect(title(b, "Task B")).toBeVisible();
  await expect(title(b, "Task A")).toHaveCount(0);
  await b.context().close();
});

test("turn off sync keeps tasks", async ({ freshPage: page }) => {
  await openApp(page, { legacyKey: true });
  await add(page, "Stays put");
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Turn off sync on this device" }).click();
  const confirm = page.getByRole("dialog", { name: "Turn off sync on this device?" });
  await expect(confirm.getByText("Tasks stay on this device and on the server. This device stops syncing until you turn sync on again with your key.")).toBeVisible();
  await confirm.getByRole("button", { name: "Turn off sync" }).click();
  await expect(dialog.getByRole("button", { name: "Turn on sync" })).toBeVisible();
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
  await expect(title(page, "Stays put")).toBeVisible();
  await expect(syncButton(page)).toHaveCount(0);
  await page.reload();
  await expect(title(page, "Stays put")).toBeVisible();
  expect(await deviceMode(page)).toBe("local");
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("turning sync off and on again with the same key never asks", async ({ freshPage: page }) => {
  await openApp(page);
  await add(page, "Before");
  const key = await page.evaluate(() => window.__prio!.call<string>({ op: "showKey" }));
  await syncNow(page);
  await page.evaluate(() => window.__prio!.call({ op: "clearKey" }));
  await add(page, "While off");
  await joinFromSettings(page, key);
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog.getByRole("button", { name: "Turn off sync on this device" })).toBeVisible({ timeout: 15_000 });
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
  await expect(title(page, "Before")).toBeVisible();
  await expect(title(page, "While off")).toBeVisible();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("fresh device joining needs no choice", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await openApp(b, { paired: false });
  await b.getByRole("button", { name: "Join with existing key" }).click();
  await b.getByRole("textbox", { name: "Sync key" }).fill(key);
  await b.getByRole("button", { name: "Join", exact: true }).click();
  await expect(title(b, "Task A")).toBeVisible({ timeout: 15_000 });
  await b.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("a join that fails shows the error, stays local, and a retry succeeds", async ({ freshPage: a, browser }) => {
  const key = await syncedDevice(a, "Task A");
  const b = await newPage(browser);
  await localDevice(b, "Task B");
  await b.evaluate(() => window.__prio!.call({ op: "testFailNextJoin" }));
  await joinFromSettings(b, key);
  const q = question(b);
  await q.getByRole("radio", { name: /^Keep the server's tasks/ }).check();
  await q.getByRole("button", { name: "Continue" }).click();
  const dialog = b.getByRole("dialog", { name: "Settings" });
  await expect(dialog.getByRole("alert")).toContainText("injected join failure");
  expect(await deviceMode(b)).toBe("local");
  expect(await b.evaluate(() => window.__prio!.call({ op: "keyInfo" }))).toBeNull();
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(q.getByRole("radio", { name: /^Keep the server's tasks/ })).toBeChecked();
  await q.getByRole("button", { name: "Continue" }).click();
  await expect(dialog.getByRole("button", { name: "Turn off sync on this device" })).toBeVisible({ timeout: 15_000 });
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(title(b, "Task A")).toBeVisible();
  await expect(title(b, "Task B")).toHaveCount(0);
  await b.context().close();
});
