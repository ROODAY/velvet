// The worker's account operations, through `window.__velvet` (no UI): each test signs up its own account.
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { SessionInfo } from "../src/core/generated/SessionInfo";
import type { AccountState, DeviceMode, SignInStep, SyncState } from "../src/engine/rpc";
import { expect, openApp, signUp, test } from "./fixtures";

const add = (page: Page, title: string) => {
  const command: Command = { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } };
  return page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
};
const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task.title);
  });
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call<SyncState>({ op: "sync" }));
const account = (page: Page) => page.evaluate(() => window.__velvet!.call<AccountState>({ op: "account" }));
const deviceMode = (page: Page) => page.evaluate(() => window.__velvet!.call<DeviceMode>({ op: "deviceMode" }));

/** A second browser (its own storage), with the app open and nothing chosen. */
async function secondBrowser(page: Page): Promise<Page> {
  const browser = page.context().browser()!;
  const context = await browser.newContext();
  const b = await context.newPage();
  await openApp(b, { paired: false });
  return b;
}

/** A pairing code made on `from`, redeemed on `to`. */
async function pair(from: Page, to: Page): Promise<SignInStep> {
  const { code } = await from.evaluate(() => window.__velvet!.call<{ code: string; expiresMs: number }>({ op: "pairCode" }));
  return to.evaluate((c) => window.__velvet!.call<SignInStep>({ op: "redeemCode", code: c }), code);
}

test("signup then a second browser set up with a code sees the task", async ({ freshPage: a }) => {
  await openApp(a, { paired: false });
  await signUp(a);
  await add(a, "From the first browser");
  expect((await sync(a)).status).toBe("idle");
  const b = await secondBrowser(a);
  try {
    expect(await pair(a, b)).toEqual({ step: "done", applied: 0, leftOut: 0 });
    await expect.poll(() => titles(b), { timeout: 10_000 }).toContain("From the first browser");
    expect(await deviceMode(b)).toBe("synced");
  } finally {
    await b.context().close();
  }
});

test("account state carries no secret", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  const { email } = await signUp(page);
  const state = await account(page);
  expect(state).toMatchObject({ email, signedIn: true, keyFormat: 2, server: new URL("/sync", page.url()).href });
  // A session token and a raw key are 43 base64url characters; neither may reach the page.
  const secret = /[A-Za-z0-9_-]{43}/;
  expect(JSON.stringify(state)).not.toMatch(secret);
  expect(JSON.stringify(await sync(page))).not.toMatch(secret);
  expect(JSON.stringify(await page.evaluate(() => window.__velvet!.syncState))).not.toMatch(secret);
});

test("sign out keeps tasks and signing in needs no key", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  const { email, password } = await signUp(page);
  await add(page, "Kept");
  expect((await sync(page)).status).toBe("idle");
  await page.evaluate(() => window.__velvet!.call({ op: "signOut", removeData: false }));
  expect(await account(page)).toMatchObject({ email, signedIn: false });
  expect(await deviceMode(page)).toBe("synced");
  expect((await sync(page)).status).toBe("signed_out");
  expect(await titles(page)).toEqual(["Kept"]);
  const step = await page.evaluate(
    ({ email, password }) => window.__velvet!.call<SignInStep>({ op: "login", server: `${location.origin}/sync`, email, password }),
    { email, password },
  );
  expect(step).toEqual({ step: "done", applied: 0, leftOut: 0 });
  expect(await account(page)).toMatchObject({ email, signedIn: true });
  expect((await sync(page)).status).toBe("idle");
  expect(await titles(page)).toEqual(["Kept"]);
});

test("sign out and remove data returns to welcome with no tasks", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await signUp(page);
  await add(page, "Gone");
  await page.evaluate(() => window.__velvet!.call({ op: "signOut", removeData: true }));
  expect(await deviceMode(page)).toBe("welcome");
  expect(await account(page)).toBeNull();
  expect(await titles(page)).toEqual([]);
  expect((await sync(page)).status).toBe("local");
});

test("a revoked session reads signed_out", async ({ freshPage: a }) => {
  await openApp(a, { paired: false });
  await signUp(a);
  expect((await sync(a)).status).toBe("idle");
  const b = await secondBrowser(a);
  try {
    expect((await pair(a, b)).step).toBe("done");
    // The second browser signs the first one out.
    const sessions = await b.evaluate(() => window.__velvet!.call<SessionInfo[]>({ op: "sessions" }));
    const first = sessions.filter((s) => s.kind === "device" && !s.current);
    expect(first).toHaveLength(1);
    await b.evaluate((id) => window.__velvet!.call({ op: "revokeSession", sessionId: id }), first[0].id);
  } finally {
    await b.context().close();
  }
  expect((await sync(a)).status).toBe("signed_out");
  expect(await account(a)).toMatchObject({ signedIn: false });
  expect(await deviceMode(a)).toBe("synced");
});
