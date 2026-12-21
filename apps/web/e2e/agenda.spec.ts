// The agenda: every dated task by day, a task with a date and a deadline on both days, Past in red.
import type { Browser, Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListKey } from "../src/core/generated/ListKey";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

type Extra = { list?: ListKey; parent?: string; when?: When; deadline?: string };
async function addTask(page: Page, title: string, x: Extra = {}): Promise<string> {
  const out = await exec(page, { AddTask: { list: x.list ?? "MyTasks", parent: x.parent ?? null, title, details: "", when: x.when ?? null, deadline: x.deadline ?? null, starred: false, repeat: null } });
  return (out as { Task: string }).Task;
}

const agenda = (page: Page) => page.getByRole("region", { name: "Agenda" });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const row = (scope: Locator, title: string) => rows(scope).filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const snack = (page: Page, text: string) => page.getByTestId("snackbar").filter({ hasText: text });

/** Monday 2026-12-21, 12:00 UTC, in UTC on both the page and the worker (the e2e-only `testNow` and `testTz`). */
const NOW = Date.UTC(2026, 11, 21, 12, 0);
async function utcPage(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext({ timezoneId: "UTC" })).newPage();
  await page.clock.setFixedTime(new Date(NOW));
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), NOW);
  await page.evaluate(() => window.__velvet!.call({ op: "testTz", tz: "UTC" }));
  return page;
}

test("the agenda shows each dated task on its day, a date-and-deadline task on both, and Past first", async ({ browser }) => {
  const page = await utcPage(browser);
  const home = ((await exec(page, { CreateList: { name: "Home" } })) as { List: ListKey }).List;
  await addTask(page, "Old date", { when: { AllDay: "2026-12-19" } });
  await addTask(page, "Passed deadline", { deadline: "2026-12-18" });
  await addTask(page, "Both", { when: { AllDay: "2026-12-22" }, deadline: "2026-12-24" });
  await addTask(page, "Timed", { when: { At: "2026-12-22T15:00:00Z" } });
  await addTask(page, "Same day", { when: { AllDay: "2026-12-26" }, deadline: "2026-12-26" });
  const errands = await addTask(page, "Errands", { list: home });
  await addTask(page, "Post office", { list: home, parent: errands, when: { AllDay: "2026-12-26" } });
  await addTask(page, "No date");

  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Agenda" }).click();
  await expect(page).toHaveURL(/\/agenda/);
  const a = agenda(page);
  await expect(a.getByTestId("date-heading")).toHaveText(["Past", "Today", "Tomorrow", "Thu, Dec 24", "Sat, Dec 26"]);
  await expect(a.getByText("Nothing today")).toBeVisible();
  // Inside a day: all-day rows, then timed ones. "Both" twice: its date, then its deadline's day.
  await expect(a.getByTestId("task-title")).toHaveText(["Passed deadline", "Old date", "Both", "Timed", "Both", "Same day", "Post office"]);
  await expect(rows(a).filter({ hasText: "No date" })).toHaveCount(0);

  // Deadline rows say so; a passed one is red (the colour of the Past heading). Rows in Past show their date.
  const red = await a.getByTestId("date-heading").first().evaluate((el) => getComputedStyle(el).color);
  const passed = row(a, "Passed deadline");
  await expect(passed.getByTestId("deadline-label")).toHaveText("Deadline");
  await expect(passed.getByTestId("deadline-label")).toHaveCSS("color", red);
  await expect(passed.getByTestId("deadline-chip")).toHaveCSS("color", red);
  await expect(row(a, "Old date").getByTestId("chip-label")).toHaveText("Sat, Dec 19");
  const [bothDate, bothDeadline] = [row(a, "Both").nth(0), row(a, "Both").nth(1)];
  await expect(bothDate.getByTestId("deadline-label")).toHaveCount(0);
  await expect(bothDate.getByTestId("date-chip")).toBeVisible();
  await expect(bothDate.getByTestId("deadline-chip")).toBeVisible();
  await expect(bothDeadline.getByTestId("deadline-label")).toHaveText("Deadline");
  await expect(bothDeadline.getByTestId("deadline-label")).not.toHaveCSS("color", red);
  await expect(bothDeadline.getByTestId("date-chip")).toHaveCount(0);
  await expect(row(a, "Timed").getByTestId("chip-label")).toHaveText("Tomorrow, 3:00 PM");
  // Each row names its list; a subtask its parent too.
  await expect(row(a, "Both").nth(0).getByTestId("task-context")).toHaveText("My Tasks");
  await expect(row(a, "Post office").getByTestId("task-context")).toHaveText("Home · Errands");
  // No adding or dragging here.
  await expect(a.getByRole("button", { name: /Add a task/ })).toHaveCount(0);

  // Completing either row completes the task: both go; Undo brings both back.
  await bothDeadline.getByRole("button", { name: "Mark complete" }).click();
  await expect(row(a, "Both")).toHaveCount(0);
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  await expect(row(a, "Both")).toHaveCount(2);

  // A date changed in the editor moves the row to its day; the deadline row stays.
  await row(a, "Old date").getByTestId("task-title").click();
  await expect(a.getByPlaceholder("Title")).toBeFocused();
  await a.getByRole("button", { name: "Clear date" }).click();
  await page.keyboard.press("Escape");
  await expect(row(a, "Old date")).toHaveCount(0);
  await page.context().close();
});

test("a parent on the agenda can't repeat, and completing it counts its open subtasks", async ({ browser }) => {
  const page = await utcPage(browser);
  const parent = await addTask(page, "Errands", { when: { AllDay: "2026-12-21" } });
  await addTask(page, "Post office", { parent });
  await addTask(page, "Bank", { parent });
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Agenda" }).click();
  const a = agenda(page);
  await row(a, "Errands").getByTestId("task-title").click();
  await expect(a.getByRole("button", { name: "Repeat" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await row(a, "Errands").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "3 tasks completed")).toBeVisible();
  await page.context().close();
});

test("a completed row stays in place for a moment with its other row, then both leave", async ({ browser }) => {
  const page = await utcPage(browser);
  await addTask(page, "Both", { when: { AllDay: "2026-12-22" }, deadline: "2026-12-24" });
  await addTask(page, "Other", { when: { AllDay: "2026-12-22" } });
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Agenda" }).click();
  const a = agenda(page);
  await expect(a.getByTestId("task-title")).toHaveText(["Other", "Both", "Both"]);
  const held = a.locator("[data-testid=task-row][aria-hidden=true]");
  await row(a, "Both").nth(1).getByRole("button", { name: "Mark complete" }).click();
  // Both rows checked in their places (the deadline's day keeps its heading meanwhile), then both gone.
  await expect(held).toHaveCount(2);
  await expect(a.getByTestId("date-heading")).toHaveText(["Today", "Tomorrow", "Thu, Dec 24"]);
  await expect(held).toHaveCount(0);
  await expect(a.getByTestId("task-title")).toHaveText(["Other"]);
  await expect(a.getByTestId("date-heading")).toHaveText(["Today", "Tomorrow"]);
  await page.context().close();
});

test("the agenda moves on at midnight", async ({ browser }) => {
  const page = await utcPage(browser);
  await addTask(page, "Tomorrow's", { when: { AllDay: "2026-12-22" } });
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Agenda" }).click();
  const a = agenda(page);
  await expect(a.getByTestId("date-heading")).toHaveText(["Today", "Tomorrow"]);
  const next = NOW + 24 * 3_600_000;
  await page.clock.setFixedTime(new Date(next));
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), next);
  await expect(a.getByTestId("date-heading")).toHaveText(["Today"]);
  await expect(a.getByTestId("task-title")).toHaveText(["Tomorrow's"]);
  await page.context().close();
});
