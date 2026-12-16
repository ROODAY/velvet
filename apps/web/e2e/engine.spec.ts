import type { Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import { expect, openApp, test } from "./fixtures";

const add = (title: string): Command => ({
  AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null },
});

async function addTask(page: Page, title: string) {
  const command = add(title);
  await page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
}

// Read tasks through the engine, independent of what the board renders.
const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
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

/** What the browser stores: every record (the backup export has deleted ones too), and how many changes wait to be sent. */
const stored = (page: Page) =>
  page.evaluate(async () => {
    const out = await window.__velvet!.call<{ Export: string }>({ op: "exec", command: "ExportJson" });
    const records = (JSON.parse(out.Export) as { records: { uuid: string; data: Record<string, string> }[] }).records;
    const unsent = await new Promise<number>((resolve, reject) => {
      const open = indexedDB.open("velvet");
      open.onerror = () => reject(open.error ?? new Error("cannot open the tasks"));
      open.onsuccess = () => {
        const n = open.result.transaction("operations").objectStore("operations").index("operations_by_unsynced").count();
        n.onsuccess = () => {
          open.result.close();
          resolve(n.result);
        };
        n.onerror = () => reject(n.error ?? new Error("cannot count the changes"));
      };
    });
    return { records, unsent };
  });

/** Opens the app on this device only, so no sync can run. */
async function openLocal(page: Page) {
  await openApp(page, { paired: false });
  await page.evaluate(() => window.__velvet!.call({ op: "setLocalOnly" }));
  await addTask(page, "Kept");
}
const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

test("a command undone before any sync leaves nothing to send", async ({ freshPage: page }) => {
  await openLocal(page);
  const before = await stored(page);
  const { Task: id } = (await exec(page, add("Undone"))) as { Task: string };
  const added = await stored(page);
  expect(added.records.map((r) => r.uuid)).toContain(id);
  expect(added.unsent).toBeGreaterThan(before.unsent);
  expect(await exec(page, "Undo")).toEqual({ Undone: true });
  // No trace of the added task, not even a deleted record.
  expect(await stored(page)).toEqual(before);

  const kept = before.records.find((r) => r.data.description === "Kept")!.uuid;
  await exec(page, { Complete: { id: kept } });
  expect((await stored(page)).unsent).toBeGreaterThan(before.unsent);
  expect(await exec(page, "Undo")).toEqual({ Undone: true });
  expect(await stored(page)).toEqual(before);
});

test("an import can be undone before it has synced", async ({ freshPage: page }) => {
  await openLocal(page);
  const before = await stored(page);
  const json = readFileSync(path.join(import.meta.dirname, "fixtures", "takeout.json"), "utf8");
  expect(await exec(page, { ImportGoogle: { json } })).toMatchObject({ Import: { lists_created: 1, tasks_created: 5 } });
  expect((await stored(page)).records.length).toBeGreaterThan(before.records.length);
  expect(await exec(page, "Undo")).toEqual({ Undone: true });
  expect(await stored(page)).toEqual(before);
  await expectTitles(page, ["Kept"]);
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
    await expect(b.getByRole("alert")).toHaveText("Velvet is open in another tab", { timeout: 10_000 });
  });

  test("a setup failure is reported as an error, not as ready", async ({ freshPage: a }) => {
    await a.addInitScript(noShared);
    await a.route("**/*.wasm", (r) => r.abort());
    await a.goto("/?test=1");
    await expect(a.getByRole("alert")).toContainText("engine worker failed", { timeout: 15_000 });
  });
});
