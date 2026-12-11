// A web device from 0.3.x (a bare `prio1:` sync key, no account) moves to an account without losing a task.
import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { AccountState } from "../src/engine/rpc";
import { TEST_PASSWORD, expect, openApp, prioAdmin, readSetting, test, writeSettings } from "./fixtures";

// Every console line of the test's page (page and engine worker), checked after the test: none may carry a token, a
// key, a password or a pairing code. The page runs the engine as a dedicated worker (the app's fallback without
// SharedWorker), whose console and requests Playwright sees; a SharedWorker's it doesn't.
let consoleLines: string[] = [];
let secrets: string[] = [];
const KEY_LIKE = /[A-Za-z0-9_-]{43}/;

function watchConsole(page: Page) {
  void page.addInitScript(() => {
    delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
  });
  page.on("console", (m) => consoleLines.push(m.text()));
  page.on("worker", (w) => w.on("console", (m) => consoleLines.push(m.text())));
  page.on("pageerror", (e) => {
    consoleLines.push(e.message);
    console.log("[pageerror]", e.message);
  });
}

const leaks = () => consoleLines.filter((l) => KEY_LIKE.test(l) || /prio:\/\/pair/.test(l) || secrets.some((x) => l.includes(x)));

test.beforeEach(() => {
  consoleLines = [];
  secrets = [TEST_PASSWORD];
});

test.afterEach(() => {
  expect(leaks()).toEqual([]);
});

const add = (page: Page, title: string) => {
  const command: Command = { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } };
  return page.evaluate((c) => window.__prio!.call({ op: "exec", command: c }), command);
};
const taskTitle = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });

test("a 0.3.x web device signs in without its key and keeps its tasks", async ({ browser, cli, sharedServer, baseURL }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with PRIO_SYNC_TARGET)");
  test.setTimeout(120_000);
  const origin = new URL(baseURL!).origin;

  // The 0.3.x account: a bare key on this site's server, made an account by the operator (as the upgrade notes say).
  const generated = await cli(["key-generate", "--server", `${origin}/sync`]);
  const key = /prio1:[A-Za-z0-9_-]+/.exec(generated)?.[0];
  if (key === undefined) throw new Error("key-generate printed no key");
  secrets.push(key);
  const { client_id: clientId } = JSON.parse(await cli(["key-info", "--json"])) as { client_id: string };
  const email = `t-${randomUUID()}@example.test`;
  const created = await prioAdmin(sharedServer.dataDir!, ["create-user", email, "--client-id", clientId, "--allow-taskwarrior"]);
  const reset = /#\/reset\?[A-Za-z0-9_=&%.-]+/.exec(created)?.[0];
  if (reset === undefined) throw new Error(`no set-password link in: ${created}`);
  // Another 0.3.x device (the CLI, plain route) synced a task.
  await cli(["add", "From 0.3"]);
  await cli(["sync"]);

  const page = await (await browser.newContext()).newPage();
  watchConsole(page);
  try {
    // A static file of the app's origin: no app script runs, so the store is written as 0.3.x left it: its key and
    // the account it last synced with. (0.3.x had no server setting: the key named its server.)
    await page.goto("/favicon.ico");
    await writeSettings(page, { syncKey: key, lastClientId: clientId });
    const requests: string[] = [];
    page.on("request", (r) => {
      if (new URL(r.url()).pathname.startsWith("/sync/")) requests.push(r.url());
    });
    await openApp(page);
    // Work done offline after the upgrade, never synced anywhere.
    await add(page, "Made offline");
    await expect(taskTitle(page, "Made offline")).toBeVisible();
    const status = page.getByRole("button", { name: "Signed out. Sign in again to keep syncing." });
    await expect(status).toBeVisible();
    await page.evaluate(() => window.__prio!.call({ op: "sync" }));
    await page.waitForTimeout(2500); // past the worker's sync after an edit
    expect(requests).toEqual([]);
    expect(await page.evaluate(() => window.__prio!.call<string>({ op: "deviceMode" }))).toBe("synced");

    // The operator's set-password link.
    await page.goto(`/?test=1${reset}`);
    await page.getByLabel("New password", { exact: true }).fill(TEST_PASSWORD);
    await page.getByRole("button", { name: "Set password" }).click();
    await expect(page.getByText("Your password is set. Sign in with it on each device.")).toBeVisible();
    await page.getByRole("button", { name: "Continue" }).click();

    // The top bar's status opens Settings, which offers Sign in; the stored key is used, so there is no key step.
    await status.click();
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await expect(dialog.getByText("Signed out. Sign in again to keep syncing.")).toBeVisible();
    await dialog.getByRole("button", { name: "Sign in" }).click();
    await dialog.getByRole("textbox", { name: "Email" }).fill(email);
    await dialog.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await dialog.getByRole("button", { name: "Sign in" }).click();
    await expect(dialog.getByText(`Signed in as ${email}`, { exact: false })).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole("textbox", { name: "Encryption key" })).toHaveCount(0);
    await dialog.getByRole("button", { name: "Close" }).click();

    await expect(taskTitle(page, "From 0.3")).toBeVisible({ timeout: 15_000 });
    await expect(taskTitle(page, "Made offline")).toBeVisible();
    expect(await page.evaluate(() => window.__prio!.call<AccountState>({ op: "account" }))).toMatchObject({ email, clientId, keyFormat: 1, signedIn: true });
    // The stored key did its job: the encryption key holds the same secret now.
    expect(await readSetting(page, "syncKey")).toBeUndefined();

    // The other 0.3.x device sees the offline task.
    await cli(["sync"]);
    const shown = JSON.parse(await cli(["--json", "show"])) as { open: { task: { title: string } }[] };
    expect(shown.open.map((n) => n.task.title).sort()).toEqual(["From 0.3", "Made offline"]);
  } finally {
    await page.context().close();
  }
});

test("a pasted 0.3.x prio://join link asks for the password, then needs no key", async ({ browser, cli, sharedServer, baseURL }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with PRIO_SYNC_TARGET)");
  const origin = new URL(baseURL!).origin;
  const generated = await cli(["key-generate", "--server", `${origin}/sync`]);
  const key = /prio1:[A-Za-z0-9_-]+/.exec(generated)?.[0];
  if (key === undefined) throw new Error("key-generate printed no key");
  secrets.push(key);
  const { client_id: clientId } = JSON.parse(await cli(["key-info", "--json"])) as { client_id: string };
  const email = `t-${randomUUID()}@example.test`;
  const created = await prioAdmin(sharedServer.dataDir!, ["create-user", email, "--client-id", clientId, "--allow-taskwarrior"]);
  const token = /#\/reset\?token=([A-Za-z0-9_-]+)/.exec(created)?.[1];
  if (token === undefined) throw new Error(`no set-password link in: ${created}`);
  secrets.push(token);
  const set = await fetch(`${sharedServer.url}/account/api/reset/confirm`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ token, new_password: TEST_PASSWORD }) });
  expect(set.status).toBe(204);
  await cli(["add", "Linked"]);
  await cli(["sync"]);
  // Another spelling of this site's server: the worker reads it normalized.
  const link = `prio://join?server=${encodeURIComponent(`${origin}/sync/`)}&key=${key}`;

  const page = await (await browser.newContext()).newPage();
  watchConsole(page);
  try {
    await openApp(page, { paired: false });
    await page.getByRole("button", { name: "Set up with a code" }).click();
    await page.getByRole("textbox", { name: "Code" }).fill(link);
    await page.getByRole("button", { name: "Continue" }).click();
    // The link can't sign in by itself: the Sign in form, on the link's server.
    await expect(page.getByRole("textbox", { name: "Server" })).toHaveValue(`${origin}/sync`);
    await page.getByRole("textbox", { name: "Email" }).fill(email);
    await page.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await page.getByRole("button", { name: "Sign in" }).click();
    await expect(taskTitle(page, "Linked")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole("textbox", { name: "Encryption key" })).toHaveCount(0);
    expect(await page.evaluate(() => window.__prio!.call<AccountState>({ op: "account" }))).toMatchObject({ email, clientId, server: `${origin}/sync`, signedIn: true });
  } finally {
    await page.context().close();
  }
});

test("a 0.3.x web device can stay on this device only and keeps its tasks", async ({ browser, cli, baseURL }) => {
  const origin = new URL(baseURL!).origin;
  const generated = await cli(["key-generate", "--server", `${origin}/sync`]);
  const key = /prio1:[A-Za-z0-9_-]+/.exec(generated)?.[0];
  if (key === undefined) throw new Error("key-generate printed no key");
  secrets.push(key);
  const { client_id: clientId } = JSON.parse(await cli(["key-info", "--json"])) as { client_id: string };

  const page = await (await browser.newContext()).newPage();
  watchConsole(page);
  try {
    await page.goto("/favicon.ico");
    await writeSettings(page, { syncKey: key, lastClientId: clientId });
    await openApp(page);
    await add(page, "Kept local");
    await page.getByRole("button", { name: "Signed out. Sign in again to keep syncing." }).click();
    const dialog = page.getByRole("dialog", { name: "Settings" });
    for (const name of ["Sign in", "Create account", "Use on this device only"]) await expect(dialog.getByRole("button", { name, exact: true })).toBeVisible();
    // From the choice on: no sync request.
    const requests: string[] = [];
    page.on("request", (r) => {
      if (new URL(r.url()).pathname.startsWith("/sync/")) requests.push(r.url());
    });
    await dialog.getByRole("button", { name: "Use on this device only" }).click();
    await expect(dialog.getByText("Sync is off on this device. Your tasks are stored only here.")).toBeVisible();
    expect(await page.evaluate(() => window.__prio!.call<string>({ op: "deviceMode" }))).toBe("local");
    expect(await readSetting(page, "syncKey")).toBeUndefined();
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(taskTitle(page, "Kept local")).toBeVisible();
    await page.evaluate(() => window.__prio!.call({ op: "sync" }));
    await page.waitForTimeout(2500); // past the worker's sync after an edit
    await page.reload();
    await expect(taskTitle(page, "Kept local")).toBeVisible();
    await expect(page.getByRole("button", { name: /sync/i })).toHaveCount(0);
    expect(requests).toEqual([]);
  } finally {
    await page.context().close();
  }
});
