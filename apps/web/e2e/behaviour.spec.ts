import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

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
  await expect(page.getByRole("heading", { level: 1, name: "Velvet" })).toHaveCount(1);
});

test("calendar today follows engine clock", async ({ freshPage: page }) => {
  const at = new Date(2027, 2, 1, 10, 0);
  await page.clock.setFixedTime(at);
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), at.getTime());
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await expect(picker.getByText("March 2027")).toBeVisible();
  const today = picker.locator("[aria-current=date]");
  await expect(today).toHaveCount(1);
  await expect(today).toHaveText("1");
});

test("the date picker steps over spring-forward in New York", async ({ browser, syncServer }) => {
  void syncServer;
  const context = await browser.newContext({ timezoneId: "America/New_York" });
  const page = await context.newPage();
  await page.clock.setFixedTime(new Date("2027-03-10T15:00:00Z"));
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("Clocks forward");
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await expect(picker.getByText("March 2027")).toBeVisible();
  await picker.getByRole("gridcell", { name: "14", exact: true }).click();
  await picker.getByRole("combobox", { name: "Set time" }).fill("9:30am");
  await picker.getByRole("button", { name: "Done" }).click();
  await expect(picker).toHaveCount(0);
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await page.keyboard.press("Enter");
  await c.getByTestId("card-title").click();
  await expect(c.getByTestId("task-row").filter({ hasText: "Clocks forward" }).getByTestId("chip-label")).toHaveText("Sunday, 9:30 AM");
  // 9:30 on the 14th is after the jump (EDT, UTC-4), not 9:30 EST.
  const v = await page.evaluate(() => window.__velvet!.call<{ open: { task: { when: { At?: string } | null } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(v.open[0].task.when).toEqual({ At: "2027-03-14T13:30:00Z" });
  await context.close();
});

test("a time picked from the list by mouse applies and keeps the editor open", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("By mouse");
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await picker.getByRole("combobox", { name: "Set time" }).click();
  // A real pointer sequence (move, down, up) on the option, which lives in a popper outside the picker.
  const option = page.getByRole("option", { name: "2:30 AM", exact: true });
  const box = (await option.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.up();
  await expect(picker.getByRole("combobox", { name: "Set time" })).toHaveValue("2:30 AM");
  await picker.getByRole("button", { name: "Done" }).click();
  await expect(picker).toHaveCount(0);
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await page.keyboard.press("Enter");
  await c.getByTestId("card-title").click();
  await expect(row(c, "By mouse").getByTestId("chip-label")).toContainText("2:30 AM");
});

test("time zone change applies without reload", async ({ freshPage: page }) => {
  // The page cannot change its zone mid-test, and its clock cannot reach the worker, so the e2e-only `testNow` and
  // `testTz` requests stand in for time passing and for the machine's zone changing. `testTz` replaces only what the
  // worker reads as the machine's zone; the worker's own check (the one that runs before every request and every
  // minute) then finds the change and calls the engine's set_tz, exactly as for a real trip.
  // 2027-06-14 23:30 UTC: still the 14th in Los Angeles (16:30), already the 15th in Auckland (11:30).
  const instant = Date.UTC(2027, 5, 14, 23, 30);
  await page.clock.setFixedTime(new Date(instant));
  await openApp(page);
  const setZone = (tz: string | null) => page.evaluate((z) => window.__velvet!.call({ op: "testTz", tz: z }), tz);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), instant);
  await setZone("America/Los_Angeles");

  // A daily task due "today" in Los Angeles; completing it leaves the next one, due tomorrow.
  const add = (title: string, when: { AllDay: string }, repeat: RepeatRule | null) =>
    exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when, deadline: null, starred: false, repeat } });
  await add("Daily", { AllDay: "2027-06-14" }, { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" });
  await add("Plain", { AllDay: "2027-06-20" }, null);
  const c = card(page);
  await row(c, "Daily").getByRole("button", { name: "Mark complete" }).click();
  // The headings follow the engine's day (the chip's label follows the page's zone, which this test doesn't change).
  await exec(page, { SetListSort: { list: "MyTasks", sort: "Date" } });
  const firstHeading = c.getByTestId("date-heading").first();
  await expect(firstHeading).toHaveText("Tomorrow");
  // When the all-day task reminds depends on the engine's zone: 9:00 local.
  const reminderAt = () =>
    page.evaluate(async () => {
      const out = await window.__velvet!.call<{ title: string; fire_at: string }[]>({ op: "reminders", fromMs: Date.UTC(2027, 5, 18), toMs: Date.UTC(2027, 5, 22), allDayMinutes: 540 });
      return out.find((r) => r.title === "Plain")?.fire_at;
    });
  const la = await reminderAt();
  expect(la).toMatch(/^2027-06-20T16:00:00/); // 9:00 PDT

  // Travel with the tab open and no reload: the next one is now due today, and the reminder moves with the zone.
  await setZone("Pacific/Auckland");
  await expect(firstHeading).toHaveText("Today");
  expect(await reminderAt()).toMatch(/^2027-06-19T21:00:00/); // 9:00 NZST on the 20th is 21:00 UTC on the 19th
  // And back again.
  await setZone("America/Los_Angeles");
  await expect(firstHeading).toHaveText("Tomorrow");
  expect(await reminderAt()).toMatch(/^2027-06-20T16:00:00/);
  await setZone(null);
});
