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
    await expect(page.getByRole("alert")).toBeVisible();
    expect(await keyInfo(page)).toBeNull();
    await expect(welcome(page)).toBeVisible();
  };
  await rejected(""); // empty
  await rejected("prio2:" + good.slice("prio1:".length)); // wrong prefix
  await rejected(good.slice(0, good.length - 12)); // truncated
  // An error never contains the secret.
  await expect(page.getByRole("alert")).not.toContainText(good.slice(-20));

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
