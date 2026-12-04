import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__prio!.call<CommandOutput>({ op: "exec", command: c }), command);

async function addTask(page: Page, title: string): Promise<string> {
  const out = await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
  return (out as { Task: string }).Task;
}

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const row = (scope: Locator, title: string) => rows(scope).filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });

async function taskMenu(page: Page, scope: Locator, title: string) {
  const r = row(scope, title);
  await r.hover();
  await r.getByRole("button", { name: "Task options" }).click();
  return page.getByRole("menu");
}

async function sortBy(page: Page, label: string) {
  await card(page).getByRole("button", { name: "List options" }).click();
  await page.getByRole("menu").getByRole("menuitemradio", { name: label }).click();
}

test("move to top uses my order", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "A");
  await addTask(page, "B");
  const c = card(page);
  // My order: B is first, A is not.
  await expect(await taskMenu(page, c, "A")).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Move to top" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(await taskMenu(page, c, "B")).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Move to top" })).toHaveCount(0);
});

test("move to top hidden under date sort", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "A");
  await addTask(page, "B");
  await sortBy(page, "Date");
  const c = card(page);
  await expect(await taskMenu(page, c, "A")).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Move to top" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "Delete" })).toBeVisible();
});

test("card count is announced", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await expect(c.getByRole("list", { name: "My Tasks, 0 tasks" })).toBeAttached();
  await addTask(page, "A");
  await addTask(page, "B");
  await expect(c.getByRole("list", { name: "My Tasks, 2 tasks" })).toBeAttached();
});

test("the board has one visually hidden h1", async ({ freshPage: page }) => {
  await openApp(page);
  await expect(page.getByRole("heading", { level: 1, name: "Prio" })).toHaveCount(1);
});

test("calendar today follows engine clock", async ({ freshPage: page }) => {
  const at = new Date(2027, 2, 1, 10, 0);
  await page.clock.setFixedTime(at);
  await openApp(page);
  await page.evaluate((ms) => window.__prio!.call({ op: "testNow", ms }), at.getTime());
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await expect(picker.getByText("March 2027")).toBeVisible();
  const today = picker.locator("[aria-current=date]");
  await expect(today).toHaveCount(1);
  await expect(today).toHaveText("1");
});
