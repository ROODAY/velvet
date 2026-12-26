// The worker's account operations, through `window.__velvet` (no UI): each test signs up its own account.
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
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
