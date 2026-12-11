import type { Page } from "@playwright/test";
import { expect, openApp, test } from "./fixtures";

const keyInfo = (page: Page) => page.evaluate(() => window.__prio!.call<{ url: string } | null>({ op: "keyInfo" }));
const generate = (page: Page) => page.evaluate(() => window.__prio!.call<string>({ op: "generateKey" }));
const welcome = (page: Page) => page.getByRole("heading", { name: "Welcome to Prio" });

test("no key shows welcome instead of the board", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await expect(welcome(page)).toBeVisible();
  await expect(page.getByTestId("list-card")).toHaveCount(0);
});

test("create new requires acknowledgement", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await page.getByRole("button", { name: "Create new key" }).click();
  const field = page.getByRole("textbox", { name: "Sync key" });
  await expect(field).toHaveValue(/^prio1:/);
  await expect(page.getByText("Save this key in your password manager. If you lose it and every device, your tasks can't be recovered.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy" })).toBeVisible();
  const cont = page.getByRole("button", { name: "Continue" });
  await expect(cont).toBeDisabled();
  // Showing the key stores nothing.
  expect(await keyInfo(page)).toBeNull();
  const shown = await field.inputValue();
  await page.getByRole("checkbox", { name: "I've saved it" }).check();
  await cont.click();
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  const info = await keyInfo(page);
  expect(info!.url).toBe(new URL("/sync", page.url()).href);
  // The stored key is the one that was shown.
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Show key" }).click();
  await expect(page.getByRole("textbox", { name: "Sync key" })).toHaveValue(shown);
});

test("join rejects bad keys", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await page.getByRole("button", { name: "Join with existing key" }).click();
  const field = page.getByRole("textbox", { name: "Sync key" });
  const join = page.getByRole("button", { name: "Join", exact: true });
  const good = await generate(page);

  const rejected = async (value: string) => {
    await field.fill(value);
    await join.click();
    await expect(page.getByRole("alert")).toContainText("That isn't a valid Prio sync key (");
    // No alert ever shows part of the secret.
    await expect(page.getByRole("alert").filter({ hasText: good.slice(6, 26) })).toHaveCount(0);
    expect(await keyInfo(page)).toBeNull();
    await expect(welcome(page)).toBeVisible();
  };
  await rejected(""); // empty
  await rejected("prio2:" + good.slice("prio1:".length)); // wrong prefix
  await rejected(good.slice(0, good.length - 12)); // truncated

  // Whitespace around a valid key is fine.
  await field.fill(`  \n${good}\n  `);
  await join.click();
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  expect(await keyInfo(page)).not.toBeNull();
});

test("join with CLI key syncs existing tasks", async ({ freshPage: page, cli }) => {
  await openApp(page, { paired: false });
  const key = await generate(page);
  await cli(["key-set", "-"], { key });
  await cli(["add", "Made by the CLI"]);
  await cli(["sync"]);

  await page.getByRole("button", { name: "Join with existing key" }).click();
  await page.getByRole("textbox", { name: "Sync key" }).fill(key);
  await page.getByRole("button", { name: "Join", exact: true }).click();
  await expect(page.getByTestId("task-title").filter({ hasText: "Made by the CLI" })).toBeVisible({ timeout: 15_000 });
});

/** The same key pointed at another server (wire format: URL-safe base64 of JSON {u, c, s}). */
function withUrl(key: string, url: string): string {
  const wire = JSON.parse(Buffer.from(key.slice("prio1:".length), "base64url").toString("utf8")) as Record<string, string>;
  return "prio1:" + Buffer.from(JSON.stringify({ ...wire, u: url })).toString("base64url");
}

test("a key for another server is accepted with a warning", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  const foreign = withUrl(await generate(page), "http://127.0.0.1:9/sync");
  await page.getByRole("button", { name: "Join with existing key" }).click();
  await page.getByRole("textbox", { name: "Sync key" }).fill(foreign);
  // The key's URL fills the server field, which still held its default.
  await expect(page.getByRole("textbox", { name: "Server" })).toHaveValue("http://127.0.0.1:9/sync");
  const warning = "This site can't reach http://127.0.0.1:9/sync. It can only sync with a server at its own address.";
  await expect(page.getByText(warning)).toBeVisible();
  // Joining checks the server first: an unreachable one is reported and nothing is stored.
  await page.getByRole("button", { name: "Join", exact: true }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  expect(await keyInfo(page)).toBeNull();
  // A key stored some other way (here, setKey) shows the warning in Settings.
  await page.evaluate((k) => window.__prio!.call({ op: "setKey", key: k }), foreign);
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  expect((await keyInfo(page))!.url).toBe("http://127.0.0.1:9/sync");
  await page.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByRole("dialog", { name: "Settings" }).getByText(warning)).toBeVisible();
});

test("a key for this site shows no warning", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await page.getByRole("button", { name: "Join with existing key" }).click();
  await page.getByRole("textbox", { name: "Sync key" }).fill(await generate(page));
  await expect(page.getByRole("button", { name: "Join", exact: true })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Server" })).toHaveValue(new URL("/sync", page.url()).href);
  await expect(page.getByText(/This site can't reach/)).toHaveCount(0);
});

test("a pasted key's URL fills the server field only while it holds its default", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  const foreign = withUrl(await generate(page), "https://tasks.example.com/sync");
  await page.getByRole("button", { name: "Join with existing key" }).click();
  const server = page.getByRole("textbox", { name: "Server" });
  // A trailing slash and whitespace still count as the default.
  await server.fill(` ${new URL("/sync", page.url()).href}/ `);
  await page.getByRole("textbox", { name: "Sync key" }).fill(foreign);
  await expect(server).toHaveValue("https://tasks.example.com/sync");
  // A server the person typed stays.
  await server.fill("https://new.example.com/sync");
  await page.getByRole("textbox", { name: "Sync key" }).fill("");
  await page.getByRole("textbox", { name: "Sync key" }).fill(foreign);
  await expect(server).toHaveValue("https://new.example.com/sync");
});

test("use on this device only opens the board without a key", async ({ freshPage: page }) => {
  await openApp(page, { paired: false });
  await page.getByRole("button", { name: "Use on this device only" }).click();
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  expect(await keyInfo(page)).toBeNull();
  expect(await page.evaluate(() => window.__prio!.call<string>({ op: "deviceMode" }))).toBe("local");
  await page.reload();
  await expect(page.getByTestId("list-card").first()).toBeVisible();
});
