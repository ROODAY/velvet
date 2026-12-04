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

const taskTitles = (page: Page) => page.getByTestId("task");

test("persists across reload", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Persist me");
  await expect(taskTitles(page)).toHaveText(["Persist me"]);
  await page.reload();
  await expect(taskTitles(page)).toHaveText(["Persist me"], { timeout: 15_000 });
});

test("two tabs share one engine", async ({ freshPage: a }) => {
  const b = await a.context().newPage();
  await openApp(a);
  await openApp(b);
  await addTask(a, "From A");
  await expect(taskTitles(b)).toHaveText(["From A"], { timeout: 2000 });
  await addTask(b, "From B");
  await expect(taskTitles(a)).toHaveText(["From B", "From A"], { timeout: 2000 });
});

test("syncs with the CLI", async ({ freshPage: page, cli }) => {
  await openApp(page);
  const key = await page.evaluate(() => window.__prio!.call<string>({ op: "generateKey" }));
  expect(key).toMatch(/^prio1:/);
  await page.evaluate((k) => window.__prio!.call({ op: "setKey", key: k }), key);

  await cli(["key-set", "-"], { key });
  await cli(["add", "From CLI"]);
  await cli(["sync"]);
  await page.evaluate(() => window.__prio!.call({ op: "sync" }));
  await expect(taskTitles(page)).toContainText(["From CLI"], { timeout: 10_000 });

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
    await expect(taskTitles(a)).toHaveText(["Fallback task"]);
    await a.reload();
    await expect(taskTitles(a)).toHaveText(["Fallback task"], { timeout: 15_000 });

    const b = await a.context().newPage();
    await b.addInitScript(noShared);
    await b.goto("/?test=1");
    await expect(b.getByRole("alert")).toHaveText("Prio is open in another tab");
  });
});
