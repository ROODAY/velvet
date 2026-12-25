// Settings → Sync for a device with an account, and the account dialog: password change, sign out, delete.
import { randomUUID } from "node:crypto";
import type { Browser, Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { AccountState, DeviceMode, SessionInfo, SignInStep, SyncState } from "../src/engine/rpc";
import { TEST_PASSWORD, asAnotherAccounts, expect, forgetLastVersion, freePort, openApp, purgeSyncData, readSetting, routeSync, signUp, spawnVelvetServer, test, writeSettings } from "./fixtures";
import { startSmtpSink } from "./smtpSink";

const NEW_PASSWORD = "another long password for this test";
const WRONG_PASSWORD = "not the password at all";

// Every console line of every page of the current test (page and engine worker), checked after each test: none may
// carry a token, a key, a password or a pairing code. The pages run the engine as a dedicated worker (the app's
// fallback without SharedWorker), whose console Playwright sees; a SharedWorker's it doesn't.
let consoleLines: string[] = [];
// The secrets the current test handled: passwords, pairing codes, keys.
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

/** The console lines that carry a secret. */
const leaks = () => consoleLines.filter((l) => KEY_LIKE.test(l) || /velvettasks:\/\/pair/.test(l) || secrets.some((x) => l.includes(x)));

test.beforeEach(async ({ freshPage }) => {
  consoleLines = [];
  secrets = [TEST_PASSWORD, NEW_PASSWORD, WRONG_PASSWORD];
  watchConsole(freshPage);
});

test.afterEach(() => {
  expect(leaks()).toEqual([]);
});

async function newPage(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  watchConsole(page);
  return page;
}

const add = (page: Page, title: string) => {
  const command: Command = { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } };
  return page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
};
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call<SyncState>({ op: "sync" }));
const account = (page: Page) => page.evaluate(() => window.__velvet!.call<AccountState>({ op: "account" }));
const deviceMode = (page: Page) => page.evaluate(() => window.__velvet!.call<DeviceMode>({ op: "deviceMode" }));
const sessions = (page: Page) => page.evaluate(() => window.__velvet!.call<SessionInfo[]>({ op: "sessions" }));
const taskTitle = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });
const hostOf = (page: Page) => new URL(page.url()).host;

async function openSettings(page: Page): Promise<Locator> {
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog).toBeVisible();
  return dialog;
}

async function openAccount(page: Page): Promise<Locator> {
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: "Account and devices" }).click();
  const dialog = page.getByRole("dialog", { name: "Account and devices" });
  await expect(dialog).toBeVisible();
  return dialog;
}

/** A second device on `a`'s account, set up with a pairing code. */
async function pairedDevice(a: Page): Promise<Page> {
  const code = await a.evaluate(() => window.__velvet!.call<{ code: string }>({ op: "pairCode" }).then((r) => r.code));
  secrets.push(code);
  const b = await newPage(a.context().browser()!);
  await openApp(b, { paired: false });
  const step = await b.evaluate((c) => window.__velvet!.call<SignInStep>({ op: "redeemCode", code: c }), code);
  expect(step.step).toBe("done");
  await b.getByTestId("list-card").first().waitFor();
  return b;
}

/** Signed up, with a synced task. */
async function signedUpWithTask(page: Page, task: string): Promise<{ email: string; password: string }> {
  await openApp(page, { paired: false });
  const creds = await signUp(page);
  await page.getByTestId("list-card").first().waitFor();
  await add(page, task);
  expect((await sync(page)).status).toBe("idle");
  return creds;
}

test("settings shows who is signed in", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  const { email } = await signUp(page);
  await page.getByTestId("list-card").first().waitFor();
  const settings = await openSettings(page);
  await expect(settings.getByText(`Signed in as ${email} on ${hostOf(page)}`)).toBeVisible();
  await settings.getByRole("button", { name: "Account and devices" }).click();
  const dialog = page.getByRole("dialog", { name: "Account and devices" });
  await expect(dialog.getByText(email)).toBeVisible();
  await expect(dialog.getByText("(not confirmed)")).toHaveCount(0);
  for (const name of ["Change password", "Sign out", "Sign out and remove this device's data", "Delete account"]) {
    await expect(dialog.getByRole("button", { name, exact: true })).toBeVisible();
  }
});

test("change password signs out the ticked sessions only", async ({ freshPage: a }) => {
  test.setTimeout(90_000);
  await signedUpWithTask(a, "Shared");
  const b = await pairedDevice(a);
  const c = await pairedDevice(a);
  try {
    // b and c have the same name (the same browser): c's row is told apart by its session id.
    const cId = (await sessions(c)).find((s) => s.current)!.id;
    const dialog = await openAccount(a);
    await dialog.getByRole("button", { name: "Change password" }).click();
    const change = a.getByRole("dialog", { name: "Change password" });
    await change.getByLabel("Current password", { exact: true }).fill(TEST_PASSWORD);
    const next = NEW_PASSWORD;
    await change.getByLabel("New password", { exact: true }).fill(next);
    await expect(change.getByRole("meter", { name: "Password strength" })).toBeVisible();
    // Every other session, ticked.
    const boxes = change.getByRole("checkbox");
    await expect(boxes).toHaveCount(2);
    for (const box of await boxes.all()) await expect(box).toBeChecked();
    await expect(boxes.first()).toHaveAccessibleName(/^Velvet web on .+, last used /);
    await change.locator(`input[type="checkbox"][value="${cId}"]`).uncheck();
    await change.getByRole("button", { name: "Change", exact: true }).click();
    await expect(dialog.getByText("Password changed. 1 other device or token was signed out.")).toBeVisible();

    expect((await sync(b)).status).toBe("signed_out");
    expect((await sync(c)).status).toBe("idle");
    expect((await sync(a)).status).toBe("idle");
  } finally {
    await b.context().close();
    await c.context().close();
  }
});

test("a revoked session signs this device out and signing in needs no key", async ({ freshPage: a }) => {
  const { email } = await signedUpWithTask(a, "Before");
  const b = await pairedDevice(a);
  try {
    await expect(taskTitle(b, "Before")).toBeVisible({ timeout: 15_000 });
    const id = (await sessions(b)).find((s) => s.current)!.id;
    await a.evaluate((sessionId) => window.__velvet!.call({ op: "revokeSession", sessionId }), id);

    expect((await sync(b)).status).toBe("signed_out");
    const indicator = b.getByRole("button", { name: "Signed out. Sign in again to keep syncing." });
    await expect(indicator).toBeVisible();
    expect(await account(b)).toMatchObject({ email, signedIn: false });
    await expect(taskTitle(b, "Before")).toBeVisible();

    // The indicator opens Settings instead of syncing.
    await indicator.click();
    const settings = b.getByRole("dialog", { name: "Settings" });
    await expect(settings.getByText("Signed out. Sign in again to keep syncing.")).toBeVisible();
    await settings.getByRole("button", { name: "Sign in" }).click();
    await expect(settings.getByRole("textbox", { name: "Email" })).toHaveValue(email);
    await settings.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await settings.getByRole("button", { name: "Sign in" }).click();
    await expect(settings.getByText(`Signed in as ${email} on ${hostOf(b)}`)).toBeVisible({ timeout: 15_000 });
    await expect(settings.locator("input, textarea").and(settings.getByLabel("Encryption key"))).toHaveCount(0);
    expect(await account(b)).toMatchObject({ email, signedIn: true });

    await add(a, "After");
    expect((await sync(a)).status).toBe("idle");
    expect((await sync(b)).status).toBe("idle");
    await settings.getByRole("button", { name: "Close" }).click();
    await expect(taskTitle(b, "After")).toBeVisible();
  } finally {
    await b.context().close();
  }
});

test("sign out keeps the tasks", async ({ freshPage: page }) => {
  const { email } = await signedUpWithTask(page, "Stays put");
  const dialog = await openAccount(page);
  await dialog.getByRole("button", { name: "Sign out", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "Sign out of this device?" });
  await expect(confirm.getByText("Your tasks and key stay here, so signing back in needs only your password.")).toBeVisible();
  // Cancel changes nothing.
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  expect(await account(page)).toMatchObject({ signedIn: true });

  await dialog.getByRole("button", { name: "Sign out", exact: true }).click();
  await confirm.getByRole("button", { name: "Sign out" }).click();
  await expect(dialog).toBeHidden();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByText("Signed out. Sign in again to keep syncing.")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Sign in" })).toBeVisible();
  expect(await account(page)).toMatchObject({ email, signedIn: false });
  await settings.getByRole("button", { name: "Close" }).click();
  await expect(taskTitle(page, "Stays put")).toBeVisible();
  await page.reload();
  await expect(taskTitle(page, "Stays put")).toBeVisible();
  expect(await deviceMode(page)).toBe("synced");
});

test("sign out and remove data shows welcome", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Goes away");
  const dialog = await openAccount(page);
  await dialog.getByRole("button", { name: "Sign out and remove this device's data" }).click();
  const confirm = page.getByRole("dialog", { name: "Remove this device's tasks and key?" });
  await expect(confirm.getByText("Tasks that haven't synced are lost.")).toBeVisible();
  // Export first is offered.
  const [download] = await Promise.all([page.waitForEvent("download"), confirm.getByRole("button", { name: "Export" }).click()]);
  expect(download.suggestedFilename()).toMatch(/^velvet-export-/);
  await confirm.getByRole("button", { name: "Sign out and remove data" }).click();
  await expect(page.getByRole("heading", { name: "Welcome to Velvet" })).toBeVisible();
  expect(await account(page)).toBeNull();
  expect(await deviceMode(page)).toBe("welcome");
});

test("delete account leaves the device local with its tasks", async ({ freshPage: page }) => {
  const { email } = await signedUpWithTask(page, "Mine still");
  const dialog = await openAccount(page);
  await dialog.getByRole("button", { name: "Delete account" }).click();
  const prompt = page.getByRole("dialog", { name: "Delete account?" });
  await expect(prompt.getByText("The server's copy of every task is deleted. This device keeps its tasks, on this device only.")).toBeVisible();
  await expect(prompt.getByRole("button", { name: "Export" })).toBeVisible();
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Delete account" }).click();
  await expect(dialog).toBeHidden();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("button", { name: "Turn on sync" })).toBeVisible();
  expect(await deviceMode(page)).toBe("local");
  expect(await account(page)).toBeNull();
  await settings.getByRole("button", { name: "Close" }).click();
  await expect(taskTitle(page, "Mine still")).toBeVisible();
  // The account is gone from the server.
  await expect(
    page.evaluate(({ e, p }) => window.__velvet!.call({ op: "login", server: `${location.origin}/sync`, email: e, password: p }), { e: email, p: TEST_PASSWORD }),
  ).rejects.toThrow();
});

test("signed out after the account was deleted elsewhere: use on this device only keeps the tasks", async ({ freshPage: a }) => {
  await signedUpWithTask(a, "Shared");
  const b = await pairedDevice(a);
  try {
    await expect(taskTitle(b, "Shared")).toBeVisible({ timeout: 15_000 });
    await add(b, "Only on b");
    await a.evaluate((p) => window.__velvet!.call({ op: "deleteAccount", password: p }), TEST_PASSWORD);

    expect((await sync(b)).status).toBe("signed_out");
    const settings = await openSettings(b);
    await expect(settings.getByText("Signed out. Sign in again to keep syncing.")).toBeVisible();
    await expect(settings.getByRole("button", { name: "Sign in" })).toBeVisible();
    await settings.getByRole("button", { name: "Use on this device only" }).click();
    await expect(settings.getByRole("button", { name: "Turn on sync" })).toBeVisible();
    expect(await deviceMode(b)).toBe("local");
    expect(await account(b)).toBeNull();
    await settings.getByRole("button", { name: "Close" }).click();
    await expect(taskTitle(b, "Shared")).toBeVisible();
    await expect(taskTitle(b, "Only on b")).toBeVisible();
    await b.reload();
    await expect(taskTitle(b, "Only on b")).toBeVisible();
    expect(await deviceMode(b)).toBe("local");
  } finally {
    await b.context().close();
  }
});

test("signed out: remove this device's data shows welcome", async ({ freshPage: a }) => {
  await signedUpWithTask(a, "Shared");
  const b = await pairedDevice(a);
  try {
    const id = (await sessions(b)).find((s) => s.current)!.id;
    await a.evaluate((sessionId) => window.__velvet!.call({ op: "revokeSession", sessionId }), id);
    expect((await sync(b)).status).toBe("signed_out");

    const settings = await openSettings(b);
    await settings.getByRole("button", { name: "Remove this device's data" }).click();
    const confirm = b.getByRole("dialog", { name: "Remove this device's tasks and key?" });
    await expect(confirm.getByText("Tasks that haven't synced are lost.")).toBeVisible();
    await expect(confirm.getByRole("button", { name: "Export" })).toBeVisible();
    // Cancel changes nothing.
    await confirm.getByRole("button", { name: "Cancel" }).click();
    await expect(confirm).toBeHidden();
    expect(await account(b)).toMatchObject({ signedIn: false });

    await settings.getByRole("button", { name: "Remove this device's data" }).click();
    await confirm.getByRole("button", { name: "Remove data" }).click();
    await expect(b.getByRole("heading", { name: "Welcome to Velvet" })).toBeVisible();
    expect(await account(b)).toBeNull();
    expect(await deviceMode(b)).toBe("welcome");
    // The account and a's tasks are untouched.
    expect((await sync(a)).status).toBe("idle");
  } finally {
    await b.context().close();
  }
});

test("email unconfirmed shows and resend answers", async ({ freshPage: page }) => {
  test.setTimeout(90_000);
  const sink = await startSmtpSink();
  const server = await spawnVelvetServer(await freePort(), { SMTP_URL: `smtp://127.0.0.1:${sink.port}`, SMTP_FROM: "Velvet <velvet@example.test>" });
  try {
    await routeSync(page, server.url);
    await openApp(page, { paired: false });
    await page.getByRole("button", { name: "Use on this device only" }).click();
    await page.getByTestId("list-card").first().waitFor();
    await add(page, "Local first");

    // Turning sync on from Settings: the confirm step stays up although the account is stored.
    const settings = await openSettings(page);
    await settings.getByRole("button", { name: "Turn on sync" }).click();
    await settings.getByRole("button", { name: "Create account" }).click();
    const email = `t-${randomUUID()}@example.test`;
    await settings.getByRole("textbox", { name: "Email" }).fill(email);
    await settings.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await settings.getByRole("button", { name: "Create account" }).click();
    await settings.getByRole("checkbox", { name: "I've saved them" }).check();
    await settings.getByRole("button", { name: "Continue" }).click();
    await expect(settings.getByText("Confirm your email to start syncing. Your tasks are safe on this device.")).toBeVisible();
    await settings.getByRole("button", { name: "Continue" }).click();
    await expect.poll(() => sink.messages.length, { timeout: 15_000 }).toBe(1);

    await expect(settings.getByText(`Signed in as ${email} on ${hostOf(page)}`)).toBeVisible();
    await settings.getByRole("button", { name: "Sync now" }).click();
    await expect(settings.getByText("Confirm your email to start syncing. Your tasks are safe on this device.")).toBeVisible({ timeout: 15_000 });
    await settings.getByRole("button", { name: "Resend the email" }).click();
    await expect(settings.getByText(`We sent a new link to ${email}.`)).toBeVisible();
    await expect.poll(() => sink.messages.length, { timeout: 15_000 }).toBe(2);

    await settings.getByRole("button", { name: "Account and devices" }).click();
    const dialog = page.getByRole("dialog", { name: "Account and devices" });
    await expect(dialog.getByText("(not confirmed)")).toBeVisible();
    await dialog.getByRole("button", { name: "Resend" }).click();
    await expect(dialog.getByText(`We sent a new link to ${email}.`)).toBeVisible();
    await expect.poll(() => sink.messages.length, { timeout: 15_000 }).toBe(3);
  } finally {
    await server.stop();
    await sink.stop();
  }
});

test("wrong password in the prompt says so", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Kept");
  const dialog = await openAccount(page);
  await dialog.getByRole("button", { name: "Delete account" }).click();
  const prompt = page.getByRole("dialog", { name: "Delete account?" });
  await prompt.getByLabel("Password", { exact: true }).fill(WRONG_PASSWORD);
  await prompt.getByRole("button", { name: "Delete account" }).click();
  await expect(prompt.getByText("That password isn't right.")).toBeVisible();
  await prompt.getByRole("button", { name: "Cancel" }).click();
  expect(await account(page)).toMatchObject({ signedIn: true });
  expect((await sync(page)).status).toBe("idle");

  // The same in the password change.
  await dialog.getByRole("button", { name: "Change password" }).click();
  const change = page.getByRole("dialog", { name: "Change password" });
  await change.getByLabel("Current password", { exact: true }).fill(WRONG_PASSWORD);
  await change.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await change.getByRole("button", { name: "Change", exact: true }).click();
  await expect(change.getByText("That password isn't right.")).toBeVisible();
});

test("no secret reaches the console", async ({ freshPage: a }) => {
  // Self-contained: the secrets of a sign-up, a pairing, the key view, a refused and a real password change and a
  // sign-out pass through the page and the worker; the afterEach check then reads every console line they made.
  await signedUpWithTask(a, "Secret test");
  const key = await a.evaluate((p) => window.__velvet!.call<{ words: string; raw: string }>({ op: "showKey", password: p }), TEST_PASSWORD);
  secrets.push(key.raw, key.words);
  const b = await pairedDevice(a);
  try {
    await expect(a.evaluate((p) => window.__velvet!.call({ op: "changePassword", current: p, next: p, revoke: [] }), WRONG_PASSWORD)).rejects.toThrow();
    await a.evaluate(({ current, next }) => window.__velvet!.call({ op: "changePassword", current, next, revoke: [] }), { current: TEST_PASSWORD, next: NEW_PASSWORD });
    expect((await sync(b)).status).toBe("idle");
    await b.evaluate(() => window.__velvet!.call({ op: "signOut", removeData: false }));
    expect((await sync(b)).status).toBe("signed_out");
  } finally {
    await b.context().close();
  }
  expect(leaks()).toEqual([]);
});

test("settings' local panel hides create account when signup is closed", async ({ freshPage: page }) => {
  const server = await spawnVelvetServer(await freePort(), { SIGNUP: "closed" });
  try {
    await routeSync(page, server.url);
    await openApp(page, { paired: false });
    await page.getByRole("button", { name: "Use on this device only" }).click();
    await page.getByTestId("list-card").first().waitFor();
    const settings = await openSettings(page);
    await settings.getByRole("button", { name: "Turn on sync" }).click();
    await expect(settings.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
    await expect(settings.getByRole("button", { name: "Set up with a code" })).toBeVisible();
    // The choices show once the server has answered, so its answer decided this.
    await expect(settings.getByRole("button", { name: "Create account" })).toHaveCount(0);
  } finally {
    await server.stop();
  }
});

// ---- what Settings offers when the server's tasks and this device's don't line up ----

const MISMATCH = "This server's tasks don't match this device's. Choose which to keep.";
const CHANGES_ADDED = /^(1 change from this device was|\d+ changes from this device were) added after the key change\.$/;

/**
 * Adds a task on a device whose tasks last synced with another account, so what to keep is the person's choice. The
 * offers record the right account again.
 */
async function addDiverged(page: Page, title: string): Promise<void> {
  await asAnotherAccounts(page);
  await add(page, title);
  expect((await sync(page)).status).toBe("history_mismatch");
}

test("a history mismatch: use the server's tasks after a confirmation", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Shared");
  await addDiverged(page, "Unsynced");
  const dialog = await openSettings(page);
  await expect(dialog.getByText(MISMATCH)).toBeVisible();
  // This device synced with the account before: its changes can be added onto the server's tasks.
  for (const name of ["Use the server's tasks", "Merge", "Add this device's changes"]) {
    await expect(dialog.getByRole("button", { name, exact: true })).toBeVisible();
  }
  const confirm = page.getByRole("dialog", { name: "Replace the tasks on this device?" });
  // Cancel changes nothing: the unsynced task stays and the offer remains.
  await dialog.getByRole("button", { name: "Use the server's tasks" }).click();
  await expect(confirm.getByText("This device's tasks will be removed and replaced with the server's. Changes made on this device that never synced will be lost.")).toBeVisible();
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  await expect(dialog.getByText(MISMATCH)).toBeVisible();
  await expect(taskTitle(page, "Unsynced")).toBeVisible();
  // Confirm replaces this device's tasks with the server's.
  await dialog.getByRole("button", { name: "Use the server's tasks" }).click();
  await confirm.getByRole("button", { name: "Replace this device's tasks" }).click();
  await expect(dialog.getByText(/^Synced /)).toBeVisible({ timeout: 15_000 });
  await expect(dialog.getByRole("button", { name: "Use the server's tasks" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(taskTitle(page, "Shared")).toBeVisible();
  await expect(taskTitle(page, "Unsynced")).toHaveCount(0);
});

test("a history mismatch: merge, or add this device's changes and say how many", async ({ freshPage: page }) => {
  test.setTimeout(90_000);
  await signedUpWithTask(page, "Shared");
  await addDiverged(page, "Merged in");
  const dialog = await openSettings(page);
  await expect(dialog.getByText(MISMATCH)).toBeVisible();
  await dialog.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(dialog.getByText(/^Synced /)).toBeVisible({ timeout: 15_000 });
  await expect(dialog.getByRole("button", { name: "Merge", exact: true })).toHaveCount(0);

  await addDiverged(page, "Added on top");
  await expect(dialog.getByText(MISMATCH)).toBeVisible();
  await dialog.getByRole("button", { name: "Add this device's changes" }).click();
  await expect(page.getByText(CHANGES_ADDED)).toBeVisible({ timeout: 15_000 });
  await expect(dialog.getByText(/^Synced /)).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  for (const t of ["Shared", "Merged in", "Added on top"]) await expect(taskTitle(page, t).first()).toBeVisible();

  // The account has them: a new device sees all three.
  const b = await pairedDevice(page);
  try {
    for (const t of ["Shared", "Merged in", "Added on top"]) await expect(taskTitle(b, t).first()).toBeVisible({ timeout: 15_000 });
  } finally {
    await b.context().close();
  }
});

test("a device puts back what the server lost, and says so", async ({ freshPage: page, sharedServer }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with VELVET_SYNC_TARGET)");
  test.setTimeout(90_000);
  await signedUpWithTask(page, "Kept here");
  const { clientId } = (await account(page))!;
  await add(page, "After the backup");
  expect((await sync(page)).status).toBe("idle");
  // An older backup: this device has a change that the server doesn't.
  forgetLastVersion(sharedServer.dataDir!, clientId);
  expect((await sync(page)).status).toBe("idle");
  await expect(page.getByText("The server was missing 1 change. This device put it back.")).toBeVisible();

  // All of the account's tasks are gone.
  purgeSyncData(sharedServer.dataDir!, clientId);
  await add(page, "After the loss");
  expect((await sync(page)).status).toBe("idle");
  await expect(page.getByText(/^The server was missing \d+ changes\. This device put them back\.$/)).toBeVisible();
  expect((await sync(page)).putBack).toBeUndefined();

  // The account has them again: a new device sees them all.
  const b = await pairedDevice(page);
  try {
    for (const t of ["Kept here", "After the backup", "After the loss"]) await expect(taskTitle(b, t)).toBeVisible({ timeout: 15_000 });
  } finally {
    await b.context().close();
  }
});

test("a server restored to before the key was replaced gets the tasks back for the password", async ({ freshPage: page, sharedServer }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with VELVET_SYNC_TARGET)");
  test.setTimeout(120_000);
  const { email } = await signedUpWithTask(page, "Before the backup");
  const old = (await account(page))!.clientId;
  // The restored server: the account as it is now, before its key is replaced.
  const restored = await spawnVelvetServer(await freePort(), {}, sharedServer.dataDir!);
  try {
    expect(await page.evaluate((password) => window.__velvet!.call({ op: "rotateKey", password }), TEST_PASSWORD)).toMatchObject({ outcome: "done" });
    const key = (await readSetting(page, "encryptionKey")) as string;
    secrets.push(key);
    await add(page, "Under the new key");
    expect((await sync(page)).status).toBe("idle");
    await routeSync(page, restored.url);

    expect(await sync(page)).toMatchObject({ status: "signed_out", restored: true });
    const settings = await openSettings(page);
    await expect(settings.getByText("Your server was restored to before you changed your key. Enter your password to put your tasks back.")).toBeVisible();
    await settings.getByRole("button", { name: "Sign in" }).click();
    await settings.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await settings.getByRole("button", { name: "Sign in" }).click();
    // No key is asked for, and it stays the same.
    await expect(settings.getByText(`Signed in as ${email} on ${hostOf(page)}`)).toBeVisible({ timeout: 30_000 });
    expect(await readSetting(page, "encryptionKey")).toBe(key);
    expect((await account(page))!.clientId).not.toBe(old);
    expect((await sync(page)).status).toBe("idle");
    await settings.getByRole("button", { name: "Close" }).click();
    for (const t of ["Before the backup", "Under the new key"]) await expect(taskTitle(page, t)).toBeVisible();
  } finally {
    await restored.stop();
  }
});

test("an unfinished upload elsewhere offers the server's tasks", async ({ freshPage: page, sharedServer }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with VELVET_SYNC_TARGET)");
  test.setTimeout(90_000);
  const { email } = await signedUpWithTask(page, "Synced task");
  // A second server at this site's `/sync2` that the accounts moved to: this account, same client id, no tasks.
  const second = await spawnVelvetServer(await freePort(), {}, sharedServer.dataDir!);
  try {
    await page.route("**/sync2/**", async (route) => {
      const u = new URL(route.request().url());
      await route.fulfill({ response: await route.fetch({ url: second.url + u.pathname.replace(/^\/sync2/, "") + u.search }) });
    });

    // As a device whose key was replaced there: a server without the account's tasks then asks for the upload.
    const server2 = new URL("/sync2", page.url()).href;
    const [mine, server] = [await readSetting(page, "account"), await readSetting(page, "server")];
    await asAnotherAccounts(page);
    await writeSettings(page, { account: { ...(mine as object), clientId: randomUUID() }, server: server2 });
    // A sign-in there (the worker's own op; this device keeps its account until one finishes) starts the upload of
    // this device's tasks, and the upload fails midway.
    const key = (await readSetting(page, "encryptionKey")) as string;
    secrets.push(key);
    let step = await page.evaluate(({ server, email, password }) => window.__velvet!.call<SignInStep>({ op: "login", server, email, password }), { server: server2, email, password: TEST_PASSWORD });
    if (step.step === "words") step = await page.evaluate(() => window.__velvet!.call<SignInStep>({ op: "signInContinue", choice: "words_saved" }));
    expect(step.step).toBe("upload");
    await page.route("**/sync2/s/**/add-*/**", (r) => r.fulfill({ status: 500, body: "" }));
    await expect(page.evaluate(() => window.__velvet!.call({ op: "signInContinue", choice: "upload" }))).rejects.toThrow();
    await writeSettings(page, { account: mine, server });
    expect(await account(page)).toMatchObject({ email, server: new URL("/sync", page.url()).href });

    // The account's own server: its sync waits on the unfinished upload.
    expect((await sync(page)).status).toBe("upload_pending");
    const dialog = await openSettings(page);
    await expect(dialog.getByText(/^This device's upload to .* hasn't finished\. Use the server's tasks to keep syncing\.$/)).toBeVisible();
    // Only the server's tasks: Merge would sync the replica the upload rebuilt, and a retry can only go to that other server.
    for (const name of ["Merge", "Retry the upload"]) await expect(dialog.getByRole("button", { name, exact: true })).toHaveCount(0);
    await dialog.getByRole("button", { name: "Use the server's tasks" }).click();
    await page.getByRole("dialog", { name: "Replace the tasks on this device?" }).getByRole("button", { name: "Replace this device's tasks" }).click();
    await expect(dialog.getByText(/^Synced /)).toBeVisible({ timeout: 15_000 });
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(taskTitle(page, "Synced task")).toBeVisible();
    expect((await sync(page)).status).toBe("idle");
  } finally {
    await second.stop();
  }
});
