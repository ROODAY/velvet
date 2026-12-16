// Settings → Account and devices → Encryption key (show it behind the password, replace it, cancel an unfinished
// replacement) and Set up Taskwarrior.
import type { Browser, Locator, Page, Route } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { AccountState, SignInStep, SyncState } from "../src/engine/rpc";
import { TEST_PASSWORD, expect, openApp, signUp, test } from "./fixtures";

const WRONG_PASSWORD = "not the password at all";
const SAVE_WORDS = "Save these in your password manager. Without them, nobody can recover your tasks.";
const ROTATION =
  "Replacing the encryption key protects future data only: anyone who synced with the old key keeps what they have. Your other devices are signed out, and each needs the new key to sign in again.";
const ROTATED = "This account's encryption key was replaced on another device: enter the new one.";
const PAUSED = "Sync paused: your encryption key is being replaced.";

// Every console line of every page of the current test (page and engine worker), checked after each test: none may
// carry a token, a key, a password or the words (as in account-settings.spec.ts). The pages run the engine as a
// dedicated worker (the app's fallback without SharedWorker), whose console Playwright sees.
let consoleLines: string[] = [];
// The secrets the current test handled: passwords, pairing codes, keys and their words.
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

/** The console lines that carry a secret (a word list counts by any run of three of its words). */
const leaks = () =>
  consoleLines.filter((l) => KEY_LIKE.test(l) || /velvettasks:\/\/pair/.test(l) || secrets.some((x) => l.includes(x) || wordRuns(x).some((r) => l.includes(r))));
const wordRuns = (s: string) => {
  const w = s.split(" ");
  return w.length < 24 ? [] : w.slice(0, -2).map((_, i) => w.slice(i, i + 3).join(" "));
};

test.beforeEach(async ({ freshPage }) => {
  consoleLines = [];
  secrets = [TEST_PASSWORD, WRONG_PASSWORD];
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

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
const add = (page: Page, title: string) => exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call<SyncState>({ op: "sync" }));
const account = (page: Page) => page.evaluate(() => window.__velvet!.call<AccountState>({ op: "account" }));
const showKey = (page: Page) => page.evaluate((password) => window.__velvet!.call<{ words: string; raw: string }>({ op: "showKey", password }), TEST_PASSWORD);
const taskTitle = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });
const tasks = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { id: string; title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task);
  });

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

/**
 * The words a list shows, in order ("1. word" items). Read in the page: in Firefox (Playwright 1.65, Firefox 159),
 * Playwright's multi-element calls on these items (`allTextContents`, `allInnerTexts`, even `evaluateAll(els =>
 * els.length)`) crash the tab's content process ("Target crashed") every time, here but not in onboarding.spec.ts;
 * single-element calls and an `evaluate` on the list work. A browser or driver bug: page code can't crash a tab.
 */
async function shownWords(list: Locator): Promise<string> {
  const items = await list.evaluate((el) => Array.from(el.querySelectorAll("li"), (li) => li.textContent ?? ""));
  return items.map((t) => t.replace(/^\s*\d+\.\s*/, "").trim()).join(" ");
}

/** Signed up, with a synced task. */
async function signedUpWithTask(page: Page, task: string): Promise<{ email: string }> {
  await openApp(page, { paired: false });
  const { email } = await signUp(page);
  await page.getByTestId("list-card").first().waitFor();
  await add(page, task);
  expect((await sync(page)).status).toBe("idle");
  return { email };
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

test("show key needs the password and shows 24 words", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Mine");
  const key = await showKey(page);
  secrets.push(key.raw, key.words);

  const dialog = await openAccount(page);
  const section = dialog.getByRole("region", { name: "Encryption key" });
  await section.getByRole("button", { name: "Show encryption key" }).click();
  const prompt = page.getByRole("dialog", { name: "Show encryption key" });
  await prompt.getByLabel("Password", { exact: true }).fill(WRONG_PASSWORD);
  await prompt.getByRole("button", { name: "Show", exact: true }).click();
  await expect(prompt.getByText("That password isn't right.")).toBeVisible();
  await expect(section.getByRole("list", { name: "Your 24 words" })).toHaveCount(0);

  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Show", exact: true }).click();
  await expect(prompt).toBeHidden();
  const words = section.getByRole("list", { name: "Your 24 words" });
  await expect(words.getByRole("listitem")).toHaveCount(24);
  expect(await shownWords(words)).toBe(key.words);
  await expect(section.getByRole("textbox", { name: "43-character key" })).toHaveValue(key.raw);
  await expect(section.getByText(SAVE_WORDS)).toBeVisible();
  await expect(section.getByRole("button", { name: "Copy" })).toHaveCount(2);

  // Hide takes the key away; showing it again asks again.
  await section.getByRole("button", { name: "Hide" }).click();
  await expect(words).toHaveCount(0);
  await expect(section.getByRole("textbox", { name: "43-character key" })).toHaveCount(0);
  await section.getByRole("button", { name: "Show encryption key" }).click();
  await expect(prompt.getByLabel("Password", { exact: true })).toHaveValue("");
  await prompt.getByRole("button", { name: "Cancel" }).click();
  await expect(words).toHaveCount(0);
});

test("replace key: the other browser is signed out, signs in with the new words, and keeps an offline edit", async ({ freshPage: a }) => {
  test.setTimeout(120_000);
  const { email } = await signedUpWithTask(a, "Shared");
  const b = await pairedDevice(a);
  try {
    await expect(taskTitle(b, "Shared")).toBeVisible({ timeout: 15_000 });
    const old = await account(a);
    secrets.push((await showKey(a)).raw);

    // B edits while offline: the edit is only on B when the key is replaced.
    await b.context().setOffline(true);
    const shared = (await tasks(b)).find((t) => t.title === "Shared")!;
    await exec(b, { UpdateTask: { id: shared.id, patch: { title: "Edited offline" } } });

    const dialog = await openAccount(a);
    const section = dialog.getByRole("region", { name: "Encryption key" });
    await section.getByRole("button", { name: "Replace encryption key" }).click();
    const prompt = a.getByRole("dialog", { name: "Replace encryption key?" });
    await expect(prompt.getByText(ROTATION)).toBeVisible();
    await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await prompt.getByRole("button", { name: "Replace key" }).click();
    const words = section.getByRole("list", { name: "Your 24 words" });
    await expect(words.getByRole("listitem")).toHaveCount(24, { timeout: 60_000 });
    await expect(prompt).toBeHidden();
    const next = await showKey(a);
    secrets.push(next.raw, next.words);
    expect(await shownWords(words)).toBe(next.words);
    await expect(section.getByText(SAVE_WORDS)).toBeVisible();
    expect((await account(a))!.clientId).not.toBe(old!.clientId);
    const done = section.getByRole("button", { name: "Done" });
    await expect(done).toBeDisabled();
    await section.getByRole("checkbox", { name: "I've saved them" }).check();
    await done.click();
    await expect(words).toHaveCount(0);

    // B, back online: signed out; signing in asks for the new key and adds its offline edit.
    await b.context().setOffline(false);
    expect((await sync(b)).status).toBe("signed_out");
    const settings = await openSettings(b);
    await settings.getByRole("button", { name: "Sign in" }).click();
    await settings.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await settings.getByRole("button", { name: "Sign in" }).click();
    await expect(settings.getByText(ROTATED)).toBeVisible({ timeout: 15_000 });
    await settings.locator("input, textarea").and(settings.getByLabel("Encryption key")).fill(next.words);
    await settings.getByRole("button", { name: "Continue" }).click();
    await expect(b.getByTestId("snackbar")).toHaveText("1 change from this device was added after the key change.", { timeout: 15_000 });
    await expect(settings.getByText(`Signed in as ${email} on`)).toBeVisible();

    expect((await sync(a)).status).toBe("idle");
    expect((await tasks(a)).map((t) => t.title)).toContain("Edited offline");
  } finally {
    await b.context().close();
  }
});

/**
 * Cuts `page`'s browser off from the commit's answer and from what it asks afterwards (the abort, then `me`), so a
 * key replacement's outcome is unknown. `land`: the commit reaches the server (only its answer is lost), else it never
 * does and the rotation stays pending. `me` before the commit goes through. `restore` checks that a commit was
 * attempted and lifts the cut.
 */
async function cutCommit(page: Page, land: boolean): Promise<{ restore(): Promise<void> }> {
  let committing = false;
  const cut = async (route: Route) => {
    const path = new URL(route.request().url()).pathname;
    const commit = path.endsWith("/account/api/rotate/commit");
    if (commit) committing = true;
    if (commit && land) await route.fetch();
    const blocked = commit || (committing && (path.endsWith("/account/api/rotate/abort") || path.endsWith("/account/api/me")));
    return blocked ? route.abort("connectionrefused") : route.fallback();
  };
  await page.context().route("**/account/api/**", cut);
  return {
    async restore() {
      expect(committing).toBe(true);
      await page.context().unroute("**/account/api/**", cut);
    },
  };
}

/**
 * `signedUpWithTask`, then waits for the sync the app runs by itself 2 s after an edit (`EDIT_SYNC_DELAY_MS` in
 * core.ts). Left pending, it could run while the commit is cut off: it can't reach the server, so the status turns to
 * offline and Cancel the key replacement goes until the next sync.
 */
async function signedUpAndSettled(page: Page, task: string): Promise<void> {
  await signedUpWithTask(page, task);
  const start = Date.now();
  // The edit comes after `start`, so its sync can't be earlier than this; the first task's is.
  const editSync = page.waitForRequest((r) => r.url().includes("/get-child-version/") && Date.now() - start >= 2000);
  await add(page, "Another");
  await editSync;
  expect((await sync(page)).status).toBe("idle");
}

const UNKNOWN = "Couldn't tell whether the key was replaced. Velvet keeps the new key on this device and finishes when the server answers.";

async function replaceInPanel(page: Page, section: Locator) {
  await section.getByRole("button", { name: "Replace encryption key" }).click();
  const prompt = page.getByRole("dialog", { name: "Replace encryption key?" });
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Replace key" }).click();
  await expect(prompt).toBeHidden({ timeout: 60_000 });
}

test("an unknown replacement's warning goes when it is cancelled in the panel", async ({ freshPage: page }) => {
  await signedUpAndSettled(page, "Mine");
  const old = (await account(page))!;
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  const section = dialog.getByRole("region", { name: "Encryption key" });

  const cut = await cutCommit(page, false);
  await replaceInPanel(page, section);
  await expect(section.getByText(UNKNOWN)).toBeVisible();
  await cut.restore();

  await section.getByRole("button", { name: "Cancel the key replacement" }).click();
  const prompt = page.getByRole("dialog", { name: "Cancel the key replacement?" });
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Cancel the replacement" }).click();
  await expect(prompt).toBeHidden();
  await expect(section.getByText(UNKNOWN)).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Cancel the key replacement" })).toHaveCount(0);
  await expect(section.getByText(/went through/)).toHaveCount(0);
  expect((await sync(page)).status).toBe("idle");
  expect((await account(page))!.clientId).toBe(old.clientId);
});

const WENT_THROUGH = "Your key replacement went through: this device now uses the new key. Your other devices need its words to sign in again: Show encryption key to see them.";

test("cancelling an unknown replacement that had gone through adopts it and says so", async ({ freshPage: page }) => {
  await signedUpAndSettled(page, "Mine");
  const old = (await account(page))!;
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  const section = dialog.getByRole("region", { name: "Encryption key" });

  const cut = await cutCommit(page, true);
  await replaceInPanel(page, section);
  await expect(section.getByText(UNKNOWN)).toBeVisible();
  await cut.restore();

  // The cancel must settle the key itself: after the abort's own `me`, no other `me` gets through (a sync can't
  // settle it in the background) until the notice is up.
  let mes = 0;
  let aborted = false;
  const onlyAbortsMe = (route: Route) => {
    const path = new URL(route.request().url()).pathname;
    if (path.endsWith("/account/api/rotate/abort")) aborted = true;
    if (path.endsWith("/account/api/me") && aborted && ++mes > 1) return route.abort("connectionrefused");
    return route.fallback();
  };
  await page.context().route("**/account/api/**", onlyAbortsMe);
  await section.getByRole("button", { name: "Cancel the key replacement" }).click();
  const prompt = page.getByRole("dialog", { name: "Cancel the key replacement?" });
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Cancel the replacement" }).click();
  await expect(prompt).toBeHidden();
  await expect(section.getByText(WENT_THROUGH)).toBeVisible();
  await expect(section.getByText(UNKNOWN)).toHaveCount(0);
  await page.context().unroute("**/account/api/**", onlyAbortsMe);
  const next = await showKey(page);
  secrets.push(next.raw, next.words);
  expect((await account(page))!.clientId).not.toBe(old.clientId);
  expect((await sync(page)).status).toBe("idle");
});

test("an unknown replacement that went through settles on the next sync and says so", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Mine");
  const old = (await account(page))!;
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  const section = dialog.getByRole("region", { name: "Encryption key" });

  const cut = await cutCommit(page, true);
  await replaceInPanel(page, section);
  await expect(section.getByText(UNKNOWN)).toBeVisible();
  await cut.restore();

  expect((await sync(page)).status).toBe("idle");
  await expect(section.getByText(UNKNOWN)).toHaveCount(0);
  await expect(section.getByText(WENT_THROUGH)).toBeVisible();
  const next = await showKey(page);
  secrets.push(next.raw, next.words);
  expect((await account(page))!.clientId).not.toBe(old.clientId);
});

test("an unfinished rotation is cancelled from Settings", async ({ freshPage: a }) => {
  test.setTimeout(120_000);
  await signedUpWithTask(a, "Before");
  const b = await pairedDevice(a);
  try {
    const old = await account(b);
    secrets.push((await showKey(a)).raw);

    // B's commit never reaches the server: the outcome is unknown and the rotation stays pending on the server.
    const cut = await cutCommit(b, false);
    const outcome = await b.evaluate((password) => window.__velvet!.call<{ outcome: string }>({ op: "rotateKey", password }), TEST_PASSWORD);
    expect(outcome).toEqual({ outcome: "unknown" });
    await cut.restore();

    const unfinished = "Your last key replacement didn't finish. Cancel it to keep syncing.";
    const bSettings = await openSettings(b);
    await expect(bSettings.getByText(unfinished)).toBeVisible();

    // A's writes wait while the rotation is pending.
    await add(a, "While pending");
    expect((await sync(a)).status).toBe("rotation_in_progress");
    const aSettings = await openSettings(a);
    await expect(aSettings.getByText(PAUSED)).toBeVisible();
    await aSettings.getByRole("button", { name: "Cancel the key replacement" }).click();
    const prompt = a.getByRole("dialog", { name: "Cancel the key replacement?" });
    await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await prompt.getByRole("button", { name: "Cancel the replacement" }).click();
    await expect(prompt).toBeHidden();
    await expect(aSettings.getByText(PAUSED)).toHaveCount(0);
    expect((await sync(a)).status).toBe("idle");

    // B's own pending key is still there until B cancels too; then it syncs under the old key.
    expect((await sync(b)).status).toBe("rotation_unfinished");
    await bSettings.getByRole("button", { name: "Cancel the key replacement" }).click();
    const bPrompt = b.getByRole("dialog", { name: "Cancel the key replacement?" });
    await bPrompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await bPrompt.getByRole("button", { name: "Cancel the replacement" }).click();
    await expect(bPrompt).toBeHidden();
    await expect(bSettings.getByText(unfinished)).toHaveCount(0);
    expect((await sync(b)).status).toBe("idle");
    expect((await account(b))!.clientId).toBe(old!.clientId);
    expect((await tasks(b)).map((t) => t.title)).toContain("While pending");
  } finally {
    await b.context().close();
  }
});

const TW_SIGNED_OUT_BY_KEY =
  "Taskwarrior was signed out. To set it up again: sync it first if you can, then move ~/.task/taskchampion.sqlite3 aside, set it up here again, and run task sync.";
const TW_SIGNED_OUT_BY_PASSWORD = "Taskwarrior was signed out. Set it up again here.";

/** Set up Taskwarrior in the open Account dialog; resolves to the shown settings (pushed to `secrets`). */
async function setUpTaskwarrior(page: Page, dialog: Locator): Promise<{ url: string; clientId: string; secret: string }> {
  const section = dialog.getByRole("region", { name: "Taskwarrior" });
  await section.getByRole("button", { name: "Set up Taskwarrior" }).click();
  const prompt = page.getByRole("dialog", { name: "Set up Taskwarrior" });
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Set up", exact: true }).click();
  await expect(prompt).toBeHidden();
  await expect(section.getByText("Add these lines to your taskrc, then run task sync:")).toBeVisible();
  const value = (name: string) => section.getByRole("listitem").filter({ hasText: name }).locator("p").nth(1).innerText();
  const shown = { url: await value("sync.server.url"), clientId: await value("sync.server.client_id"), secret: await value("sync.encryption_secret") };
  secrets.push(shown.url, shown.secret);
  return shown;
}

const taskwarriorRows = (dialog: Locator) =>
  dialog.getByRole("list", { name: "Devices and tokens" }).getByRole("listitem").filter({ hasText: /^Taskwarrior/ });

test("set up Taskwarrior adds a device and shows the settings", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Mine");
  const acct = (await account(page))!;
  const key = await showKey(page);
  secrets.push(key.raw, key.words);
  const dialog = await openAccount(page);
  const section = dialog.getByRole("region", { name: "Taskwarrior" });
  await expect(
    section.getByText("Use Taskwarrior 3 with this account. Needs Taskwarrior 3.6 or later. Setting it up adds a device named Taskwarrior, which you can sign out from the devices list."),
  ).toBeVisible();
  await expect(taskwarriorRows(dialog)).toHaveCount(0);

  const shown = await setUpTaskwarrior(page, dialog);
  for (const name of ["sync.server.url", "sync.server.client_id", "sync.encryption_secret"]) await expect(section.getByText(name, { exact: true })).toBeVisible();
  expect(shown.url).toMatch(/\/s\/[A-Za-z0-9_-]+\/$/);
  expect(shown.url.startsWith(acct.server)).toBe(true);
  expect(shown.clientId).toBe(acct.clientId);
  expect(shown.secret).toBe(key.raw);
  await expect(taskwarriorRows(dialog)).toHaveCount(1);

  await section.getByRole("button", { name: "Hide" }).click();
  await expect(section.getByText("sync.server.url")).toHaveCount(0);
  await expect(section.getByText(shown.secret)).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Set up Taskwarrior" })).toBeVisible();
});

test("set up Taskwarrior again keeps the old token listed", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Mine");
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  const first = await setUpTaskwarrior(page, dialog);
  await dialog.getByRole("region", { name: "Taskwarrior" }).getByRole("button", { name: "Hide" }).click();
  const second = await setUpTaskwarrior(page, dialog);
  expect(second.url).not.toBe(first.url);
  await expect(taskwarriorRows(dialog)).toHaveCount(2);
});

test("a key replacement says Taskwarrior was signed out", async ({ freshPage: page }) => {
  test.setTimeout(120_000);
  await signedUpWithTask(page, "Mine");
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  await setUpTaskwarrior(page, dialog);
  // Closing the dialog drops the shown settings (Settings stays open under it).
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Account and devices" }).click();
  const again = page.getByRole("dialog", { name: "Account and devices" });
  await expect(again.getByRole("region", { name: "Taskwarrior" }).getByText("sync.server.url")).toHaveCount(0);

  const section = again.getByRole("region", { name: "Encryption key" });
  await section.getByRole("button", { name: "Replace encryption key" }).click();
  const prompt = page.getByRole("dialog", { name: "Replace encryption key?" });
  await prompt.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
  await prompt.getByRole("button", { name: "Replace key" }).click();
  await expect(section.getByRole("list", { name: "Your 24 words" }).getByRole("listitem")).toHaveCount(24, { timeout: 60_000 });
  const next = await showKey(page);
  secrets.push(next.raw, next.words);
  await expect(section.getByText(TW_SIGNED_OUT_BY_KEY)).toBeVisible();
  await expect(taskwarriorRows(again)).toHaveCount(0);
});

test("a key replacement without Taskwarrior says nothing of it, and a password change that signs it out says so", async ({ freshPage: page }) => {
  test.setTimeout(120_000);
  await signedUpWithTask(page, "Mine");
  secrets.push((await showKey(page)).raw);
  const dialog = await openAccount(page);
  await setUpTaskwarrior(page, dialog);

  await dialog.getByRole("button", { name: "Change password" }).click();
  const change = page.getByRole("dialog", { name: "Change password" });
  const next = "a new password that is long enough";
  secrets.push(next);
  await change.getByLabel("Current password").fill(TEST_PASSWORD);
  await change.getByLabel("New password").fill(next);
  await expect(change.getByRole("checkbox", { name: /^Taskwarrior \(token\)/ })).toBeChecked();
  await change.getByRole("button", { name: "Change" }).click();
  await expect(change).toBeHidden();
  const section = dialog.getByRole("region", { name: "Taskwarrior" });
  await expect(section.getByText(TW_SIGNED_OUT_BY_PASSWORD)).toBeVisible();
  await expect(section.getByText("sync.server.url")).toHaveCount(0);
  await expect(taskwarriorRows(dialog)).toHaveCount(0);

  // No Taskwarrior token left: a key replacement doesn't mention it.
  const keySection = dialog.getByRole("region", { name: "Encryption key" });
  await keySection.getByRole("button", { name: "Replace encryption key" }).click();
  const prompt = page.getByRole("dialog", { name: "Replace encryption key?" });
  await prompt.getByLabel("Password", { exact: true }).fill(next);
  await prompt.getByRole("button", { name: "Replace key" }).click();
  await expect(keySection.getByRole("list", { name: "Your 24 words" }).getByRole("listitem")).toHaveCount(24, { timeout: 60_000 });
  const k = await page.evaluate((password) => window.__velvet!.call<{ words: string; raw: string }>({ op: "showKey", password }), next);
  secrets.push(k.raw, k.words);
  await expect(keySection.getByText(TW_SIGNED_OUT_BY_KEY)).toHaveCount(0);
});
