import type { Browser, Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import { expect, freePort, openApp, spawnPrioServer, test } from "./fixtures";

const addTaskCmd = (title: string): Command => ({ AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
const add = (page: Page, title: string) => page.evaluate((c) => window.__prio!.call({ op: "exec", command: c }), addTaskCmd(title));
const syncNow = (page: Page) => page.evaluate(() => window.__prio!.call<{ status: string }>({ op: "sync" }));
const serverInfo = (page: Page) => page.evaluate(() => window.__prio!.call<{ server: string | null }>({ op: "serverInfo" }));
const title = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });
const ownServer = (page: Page) => new URL("/sync", page.url()).href;

// Playwright routes requests made by the page and its dedicated workers, not by a SharedWorker: tests that route the
// sync traffic run the engine as a dedicated worker (the app's own fallback when SharedWorker is missing).
const noShared = () => {
  delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
};

async function openSettings(page: Page): Promise<Locator> {
  await page.getByRole("button", { name: "Settings" }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog).toBeVisible();
  return dialog;
}

/** Settings → Sync → Change, then Check `address`. */
async function checkServer(dialog: Locator, address: string) {
  await dialog.getByRole("button", { name: "Change" }).click();
  await dialog.getByRole("textbox", { name: "Server address" }).fill(address);
  await dialog.getByRole("button", { name: "Check" }).click();
}

// The Server → Change row is gone (Task 7): changing server is signing out and signing in elsewhere. Task 10 deletes this file.
test.skip("change to the same server under its other spelling keeps the data", async ({ freshPage: page }) => {
  await openApp(page, { legacyKey: true });
  await add(page, "Kept");
  await syncNow(page);
  const own = ownServer(page);
  const dialog = await openSettings(page);
  await expect(dialog.getByText(`Server: ${own}`)).toBeVisible();
  await checkServer(dialog, `  ${own}/  `);
  await expect(dialog.getByText("This server has your account's data.")).toBeVisible();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog.getByText(`Server: ${own}`)).toBeVisible();
  await expect(dialog.getByText(/^Synced /)).toBeVisible();
  expect((await serverInfo(page)).server).toBe(own);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(title(page, "Kept")).toBeVisible();
});

// The Server → Change row is gone (Task 7): changing server is signing out and signing in elsewhere. Task 10 deletes this file.
test.skip("check on a closed port says so and changes nothing", async ({ freshPage: page }) => {
  await openApp(page, { legacyKey: true });
  const own = ownServer(page);
  const dialog = await openSettings(page);
  await checkServer(dialog, "http://127.0.0.1:9/sync");
  await expect(dialog.getByText("Couldn't reach that address.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog.getByText(`Server: ${own}`)).toBeVisible();
  expect((await serverInfo(page)).server).toBe(own);
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
test.skip("join through a pasted prio://join link", async ({ freshPage: a, browser }) => {
  await openApp(a, { legacyKey: true });
  await add(a, "Linked");
  await syncNow(a);
  const key = await a.evaluate(() => window.__prio!.call<string>({ op: "showKey" }));
  const own = ownServer(a);
  // Another spelling of this site's server, so the field shows the link's server and not its default.
  const link = `prio://join?server=${encodeURIComponent(`${own}/`)}&key=${key}`;

  const b = await newPage(browser);
  await openApp(b, { paired: false });
  await b.getByRole("button", { name: "Join with existing key" }).click();
  await b.getByRole("textbox", { name: "Sync key" }).fill(link);
  await expect(b.getByRole("textbox", { name: "Server" })).toHaveValue(`${own}/`);
  await b.getByRole("button", { name: "Join", exact: true }).click();
  await expect(title(b, "Linked")).toBeVisible({ timeout: 15_000 });
  expect((await serverInfo(b)).server).toBe(own);
  await b.context().close();
});

test("an existing device without a server setting takes its key's URL and keeps syncing", async ({ freshPage: page }) => {
  // A dedicated worker restarts with the page, so the reload runs the worker's start-up again.
  await page.addInitScript(noShared);
  await openApp(page, { legacyKey: true });
  await add(page, "From before");
  await syncNow(page);
  const keyUrl = (await page.evaluate(() => window.__prio!.call<{ url: string }>({ op: "keyInfo" }))).url;
  const stored = () =>
    page.evaluate(
      () =>
        new Promise<unknown>((resolve, reject) => {
          const open = indexedDB.open("prio-settings", 1);
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const r = open.result.transaction("kv").objectStore("kv").get("server");
            r.onsuccess = () => {
              open.result.close();
              resolve(r.result);
            };
          };
        }),
    );
  // An install from before the setting: a key and no server.
  await page.evaluate(
    () =>
      new Promise<void>((resolve, reject) => {
        const open = indexedDB.open("prio-settings", 1);
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const tx = open.result.transaction("kv", "readwrite");
          tx.objectStore("kv").delete("server");
          tx.oncomplete = () => {
            open.result.close();
            resolve();
          };
        };
      }),
  );
  expect(await stored()).toBeUndefined();
  await page.reload();
  await page.waitForFunction(() => window.__prio !== undefined);
  expect(await page.evaluate(() => window.__prio!.call<string>({ op: "deviceMode" }))).toBe("synced");
  // Filled at start-up, before anything asked for it.
  expect(await stored()).toBe(keyUrl);
  expect((await syncNow(page)).status).toBe("idle");
  expect((await serverInfo(page)).server).toBe(keyUrl);
  await expect(title(page, "From before")).toBeVisible();
});

// ---- a second, empty sync server, reached at this site's `/sync2` ----

async function newPage(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (e) => console.log("[pageerror]", e.message));
  return page;
}

/** Sends `/sync2/...` from this page's engine to `target` (the CSP keeps the app on its own origin). */
async function routeSecond(page: Page, target: string) {
  await page.addInitScript(noShared);
  await page.route("**/sync2/**", async (route) => {
    const u = new URL(route.request().url());
    const response = await route.fetch({ url: target + u.pathname.replace(/^\/sync2/, "") + u.search });
    await route.fulfill({ response });
  });
}

const secondServer = test.extend<{ second: string }>({
  // eslint-disable-next-line no-empty-pattern
  second: async ({}, use) => {
    const server = await spawnPrioServer(await freePort());
    try {
      await use(server.url);
    } finally {
      await server.stop();
    }
  },
});

/** Device `a` holds a synced task; `b` is a second synced device on the same key. Returns the key. */
async function twoDevices(a: Page, b: Page, task: string): Promise<string> {
  await openApp(a, { legacyKey: true });
  await add(a, task);
  await syncNow(a);
  const key = await a.evaluate(() => window.__prio!.call<string>({ op: "showKey" }));
  await openApp(b, { paired: false });
  await b.evaluate((k) => window.__prio!.call({ op: "setKey", key: k }), key);
  await expect(title(b, task)).toBeVisible({ timeout: 15_000 });
  return key;
}

/** Device `a` uploads its tasks to the empty second server through Settings. */
async function uploadFrom(a: Page) {
  const second = new URL("/sync2", a.url()).href;
  const dialog = await openSettings(a);
  await checkServer(dialog, second);
  await expect(dialog.getByText("No Prio data for your account at this address.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Save" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Upload this device's tasks to this server" }).click();
  await expect(dialog.getByText(`Server: ${second}`)).toBeVisible({ timeout: 15_000 });
  await expect(dialog.getByText(/^Synced /)).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
}

/** Device `b` moves to the second server, which has data from another history: it is offered the recovery. */
async function moveToMismatch(b: Page): Promise<Locator> {
  const second = new URL("/sync2", b.url()).href;
  const dialog = await openSettings(b);
  await checkServer(dialog, second);
  await expect(dialog.getByText("This server has your account's data.")).toBeVisible();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog.getByText("This server's tasks don't match this device's. Choose which to keep.")).toBeVisible({ timeout: 15_000 });
  return dialog;
}

// The Server → Change row is gone (Task 7): changing server is signing out and signing in elsewhere. Task 10 deletes this file.
secondServer.skip("upload to an empty server, then another device keeps the server's tasks", async ({ freshPage: a, browser, second }) => {
  test.setTimeout(90_000);
  await routeSecond(a, second);
  const b = await newPage(browser);
  await routeSecond(b, second);
  await twoDevices(a, b, "Before the move");
  await add(a, "Only on the new server");
  await uploadFrom(a);
  // A change b never syncs to the old server (which b can't reach from here on; /sync2 is not matched).
  await b.route("**/sync/**", (r) => r.abort());
  await add(b, "Unsynced on b");

  const dialog = await moveToMismatch(b);
  await expect(dialog.getByText("Remove this device's tasks and use the ones from the server.", { exact: false })).toBeVisible();
  const confirm = b.getByRole("dialog", { name: "Replace the tasks on this device?" });
  // Cancel changes nothing: the unsynced change stays and the offer remains.
  await dialog.getByRole("button", { name: "Use the server's tasks" }).click();
  await expect(confirm.getByText("This device's tasks will be removed and replaced with the server's. Changes made on this device that never synced will be lost.")).toBeVisible();
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  await expect(dialog.getByText("This server's tasks don't match this device's. Choose which to keep.")).toBeVisible();
  await expect(title(b, "Unsynced on b")).toBeVisible();
  // Confirm replaces this device's tasks with the server's.
  await dialog.getByRole("button", { name: "Use the server's tasks" }).click();
  await confirm.getByRole("button", { name: "Replace this device's tasks" }).click();
  await expect(dialog.getByText(/^Synced /)).toBeVisible({ timeout: 15_000 });
  await expect(dialog.getByRole("button", { name: "Use the server's tasks" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(title(b, "Only on the new server")).toBeVisible();
  await expect(title(b, "Unsynced on b")).toHaveCount(0);
  // And both keep syncing there.
  await add(b, "From b");
  await syncNow(b);
  await syncNow(a);
  await expect(title(a, "From b")).toBeVisible();
  await b.context().close();
});

// The Server → Change row is gone (Task 7): changing server is signing out and signing in elsewhere. Task 10 deletes this file.
secondServer.skip("after an upload, another device can merge its own changes", async ({ freshPage: a, browser, second }) => {
  test.setTimeout(90_000);
  await routeSecond(a, second);
  const b = await newPage(browser);
  await routeSecond(b, second);
  await twoDevices(a, b, "Shared");
  await add(a, "From a");
  await uploadFrom(a);
  // A change b never syncs to the old server (which b can't reach from here on; /sync2 is not matched).
  await b.route("**/sync/**", (r) => r.abort());
  await add(b, "Unsynced on b");

  const dialog = await moveToMismatch(b);
  await dialog.getByRole("button", { name: "Merge" }).click();
  await expect(dialog.getByText(/^Synced /)).toBeVisible({ timeout: 15_000 });
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(title(b, "From a")).toBeVisible();
  await expect(title(b, "Unsynced on b")).toBeVisible();
  await syncNow(a);
  await expect(title(a, "Unsynced on b")).toBeVisible();
  await b.context().close();
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
secondServer.skip("a sync to a server without the account says so", async ({ freshPage: a, second }) => {
  await routeSecond(a, second);
  await openApp(a, { legacyKey: true });
  await add(a, "Here");
  await syncNow(a);
  // Not through Settings, which offers the upload instead: the request saves whatever it is given.
  await a.evaluate((s) => window.__prio!.call({ op: "setServer", server: s }), new URL("/sync2", a.url()).href);
  // With nothing to upload a sync sends nothing; a change makes the guard stop it before the upload.
  await add(a, "After the move");
  await syncNow(a);
  await expect(a.getByRole("button", { name: "This server has no tasks for your account." })).toBeVisible({ timeout: 15_000 });
  await expect(title(a, "Here")).toBeVisible();
});

/** A device with no tasks of its own uploads to the empty second server; a new device joining there finds the account. */
async function uploadEmptyThenJoin(a: Page, browser: Browser, second: string) {
  await uploadFrom(a);
  const key = await a.evaluate(() => window.__prio!.call<string>({ op: "showKey" }));
  const secondUrl = new URL("/sync2", a.url()).href;
  const c = await newPage(browser);
  await routeSecond(c, second);
  await openApp(c, { paired: false });
  await c.getByRole("button", { name: "Join with existing key" }).click();
  await c.getByRole("textbox", { name: "Sync key" }).fill(key);
  await c.getByRole("textbox", { name: "Server" }).fill(secondUrl);
  await c.getByRole("button", { name: "Join", exact: true }).click();
  await c.getByTestId("list-card").first().waitFor({ timeout: 15_000 });
  expect((await serverInfo(c)).server).toBe(secondUrl);
  expect(await c.evaluate((s) => window.__prio!.call({ op: "probeServer", server: s }), secondUrl)).toBe("has_data");
  // The account works there: a change from c reaches a.
  await add(c, "From c");
  await syncNow(c);
  await syncNow(a);
  await expect(title(a, "From c")).toBeVisible();
  await c.context().close();
}

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
secondServer.skip("a freshly joined device with no tasks can upload to an empty server", async ({ freshPage: a, browser, second }) => {
  test.setTimeout(90_000);
  await routeSecond(a, second);
  await openApp(a, { paired: false });
  await a.getByRole("button", { name: "Create new key" }).click();
  await a.getByRole("checkbox", { name: "I've saved it" }).check();
  await a.getByRole("button", { name: "Continue" }).click();
  await a.getByTestId("list-card").first().waitFor();
  expect(await a.evaluate(() => window.__prio!.call<{ open: unknown[] }>({ op: "listView", key: "MyTasks" }).then((v) => v.open.length))).toBe(0);
  await uploadEmptyThenJoin(a, browser, second);
});

// The bare-key Join and Create screens are gone (Task 6): Task 10 ports what this covered to the session sign-in.
secondServer.skip("a device that never reached its server can upload to an empty server", async ({ freshPage: a, browser, second }) => {
  test.setTimeout(90_000);
  await routeSecond(a, second);
  await a.route("**/sync/**", (r) => r.abort()); // the first server is never reached
  await openApp(a, { legacyKey: true });
  expect((await syncNow(a)).status).toBe("offline");
  await uploadEmptyThenJoin(a, browser, second);
});
