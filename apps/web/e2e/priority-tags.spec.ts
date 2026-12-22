// Priorities and tags: the line under the title, setting them, the picker, Edit tags, and search's two filters.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { NewTask } from "../src/core/generated/NewTask";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

async function addTask(page: Page, title: string, extra: Partial<NewTask> = {}): Promise<string> {
  const out = await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null, ...extra } });
  return (out as { Task: string }).Task;
}

/** A task as Taskwarrior has it: with a priority or tags Velvet itself wouldn't write. */
const importTask = (page: Page, description: string, extra: Record<string, unknown>) =>
  exec(page, { ImportTaskwarrior: { json: JSON.stringify([{ uuid: crypto.randomUUID(), status: "pending", entry: "20260101T000000Z", description, ...extra }]) } });

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const row = (scope: Locator, title: string) => scope.getByTestId("task-row").filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const line = (r: Locator) => r.getByTestId("task-line").locator("> *");

test("a row shows priority, date, deadline and tags in this order, and a completed one none of it", async ({ freshPage: page }) => {
  await openApp(page);
  const id = await addTask(page, "Renew passport", { priority: "H", when: { AllDay: "2031-05-06" }, deadline: "2031-05-07", tags: ["paperwork", "Errand"], starred: true });
  await addTask(page, "Plain");
  const r = row(card(page), "Renew passport");
  await expect(line(r)).toHaveText([/High$/, /May 6/, /May 7/, "#Errand", "#paperwork"]);
  await expect(r.getByRole("img", { name: "Priority high" })).toBeVisible();
  await expect(r.getByLabel("Tag Errand", { exact: true })).toBeVisible();
  await expect(row(card(page), "Plain").getByTestId("task-line")).toHaveCount(0);

  // The same in Starred, the agenda (on both its days) and search.
  const sidebar = page.getByRole("navigation", { name: "Sidebar" });
  await sidebar.getByRole("link", { name: "Starred" }).click();
  await expect(line(row(card(page, "Starred"), "Renew passport"))).toHaveCount(5);
  await sidebar.getByRole("link", { name: "Agenda" }).click();
  const agenda = card(page, "Agenda").getByTestId("task-row");
  await expect(agenda).toHaveCount(2);
  await expect(line(agenda.first())).toHaveText([/High$/, /May 6/, /May 7/, "#Errand", "#paperwork"]);
  await expect(line(agenda.last())).toHaveText([/High$/, /May 7/, "#Errand", "#paperwork"]);
  await page.keyboard.press("Control+f");
  await page.keyboard.type("passport");
  await expect(line(row(card(page, "Search results"), "Renew passport"))).toHaveCount(5);
  await page.keyboard.press("Escape");

  await sidebar.getByRole("link", { name: "All tasks" }).click();
  await exec(page, { Complete: { id } });
  await card(page).getByRole("button", { name: /Completed/ }).click();
  await expect(row(card(page), "Renew passport")).toBeVisible();
  await expect(row(card(page), "Renew passport").getByTestId("task-line")).toHaveCount(0);
});

test("priorities have their colours in light and dark, and one of the user's own is grey with its text", async ({ freshPage: page }) => {
  await openApp(page);
  for (const p of ["H", "M", "L"]) await addTask(page, p, { priority: p });
  await importTask(page, "own", { priority: "later" });
  const chip = (title: string) => row(card(page), title).getByTestId("priority-chip");
  for (const [scheme, colours] of [
    ["light", { H: "rgb(185, 58, 11)", M: "rgb(11, 98, 189)", L: "rgb(15, 112, 106)", own: "rgb(68, 71, 70)" }],
    ["dark", { H: "rgb(255, 155, 107)", M: "rgb(124, 184, 255)", L: "rgb(95, 208, 192)", own: "rgb(196, 199, 197)" }],
  ] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    for (const [title, colour] of Object.entries(colours)) await expect(chip(title)).toHaveCSS("color", colour);
  }
  await expect(chip("own")).toContainText("later");
  await expect(chip("own")).toHaveAccessibleName("Priority later");
  // Filled for Velvet's three, an outline for the user's own.
  const fill = (title: string) => chip(title).locator("span").first().evaluate((el) => getComputedStyle(el).fontVariationSettings);
  expect(await fill("H")).toContain("1");
  expect(await fill("own")).toContain("0");
});

test("long tags stay inside a narrow card", async ({ freshPage: page }) => {
  await page.setViewportSize({ width: 400, height: 800 });
  await openApp(page);
  await page.getByRole("button", { name: "Main menu" }).click();
  await addTask(page, "Many", { priority: "M", tags: ["a".repeat(120), "short", ...Array.from({ length: 8 }, (_, i) => `another-tag-${String.fromCharCode(97 + i)}`)] });
  const r = row(card(page), "Many");
  await expect(line(r)).toHaveCount(11);
  const box = (await r.boundingBox())!;
  for (const chip of await line(r).all()) {
    const b = (await chip.boundingBox())!;
    expect(b.x + b.width).toBeLessThanOrEqual(box.x + box.width);
    expect(b.height).toBe(24);
  }
  const main = await page.evaluate(() => ({ scroll: document.querySelector("main")!.scrollWidth, client: document.querySelector("main")!.clientWidth }));
  expect(main.scroll).toBe(main.client);
});

test("the printed list has priorities and tags", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Renew passport", { priority: "H", tags: ["paperwork"] });
  await page.evaluate(() => (window.print = () => {}));
  await card(page).getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitem", { name: "Print list" }).click();
  await page.emulateMedia({ media: "print" });
  for (const text of ["High", "#paperwork"]) {
    await expect(card(page).getByText(text)).toBeVisible();
    await expect(card(page).getByText(text)).toHaveCSS("color", "rgb(0, 0, 0)");
  }
});
