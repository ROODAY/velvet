import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import { expect, openApp, test } from "./fixtures";

const add = (title: string): Command => ({
  AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null },
});

async function addTask(page: Page, title: string) {
  const command = add(title);
  await page.evaluate((c) => window.__prio!.call({ op: "exec", command: c }), command);
}

// Read tasks through the engine, independent of what the board renders.
const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__prio!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task.title);
  });
const expectTitles = (page: Page, expected: string[], timeout = 5000) =>
  expect.poll(() => titles(page), { timeout }).toEqual(expected);

test("persists across reload", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Persist me");
  await expectTitles(page, ["Persist me"]);
  await page.reload();
  await openApp(page);
  await expectTitles(page, ["Persist me"], 15_000);
});

test("two tabs share one engine", async ({ freshPage: a }) => {
  const b = await a.context().newPage();
  await openApp(a);
  await openApp(b);
  await addTask(a, "From A");
  await expectTitles(b, ["From A"], 2000);
  // The change broadcast also reaches the open view in tab B: no reload.
  await expect(b.getByTestId("task-title").filter({ hasText: "From A" })).toBeVisible({ timeout: 2000 });
  await addTask(b, "From B");
  await expectTitles(a, ["From B", "From A"], 2000);
});

test("syncs with the CLI", async ({ freshPage: page, cli }) => {
  // Unpaired: a replica that already synced against another key cannot switch to the CLI's.
  await openApp(page, { paired: false });
  const key = await page.evaluate(() => window.__prio!.call<string>({ op: "generateKey" }));
  expect(key).toMatch(/^prio1:/);
  await page.evaluate((k) => window.__prio!.call({ op: "setKey", key: k }), key);
  await page.getByTestId("list-card").first().waitFor();

  await cli(["key-set", "-"], { key });
  await cli(["add", "From CLI"]);
  await cli(["sync"]);
  await page.evaluate(() => window.__prio!.call({ op: "sync" }));
  await expect.poll(() => titles(page), { timeout: 10_000 }).toContain("From CLI");

  await addTask(page, "From page");
  await page.evaluate(() => window.__prio!.call({ op: "sync" }));
  await cli(["sync"]);
  const shown = JSON.parse(await cli(["--json", "show"])) as { open: { task: { title: string } }[] };
  expect(shown.open.map((n) => n.task.title)).toContain("From page");
});

test.describe("without SharedWorker", () => {
  test.skip(({ browserName }) => browserName !== "chromium", "forcing the fallback is enough in one browser");

  const noShared = () => {
    delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
  };

  test("one tab works and persists; a second tab is told the engine is busy", async ({ freshPage: a }) => {
    await a.addInitScript(noShared);
    await openApp(a);
    await addTask(a, "Fallback task");
    await expectTitles(a, ["Fallback task"]);
    await a.reload();
    await openApp(a);
    await expectTitles(a, ["Fallback task"], 15_000);

    const b = await a.context().newPage();
    await b.addInitScript(noShared);
    await b.goto("/?test=1");
    await expect(b.getByRole("alert")).toHaveText("Prio is open in another tab", { timeout: 10_000 });
  });

  test("a setup failure is reported as an error, not as ready", async ({ freshPage: a }) => {
    await a.addInitScript(noShared);
    await a.route("**/*.wasm", (r) => r.abort());
    await a.goto("/?test=1");
    await expect(a.getByRole("alert")).toContainText("engine worker failed", { timeout: 15_000 });
  });
});
