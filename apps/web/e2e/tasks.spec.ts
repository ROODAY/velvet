import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__prio!.call<CommandOutput>({ op: "exec", command: c }), command);

type Extra = { parent?: string | null; details?: string; when?: When | null; starred?: boolean; repeat?: RepeatRule | null };

async function addTask(page: Page, title: string, extra: Extra = {}): Promise<string> {
  const out = await exec(page, {
    AddTask: { list: "MyTasks", parent: extra.parent ?? null, title, details: extra.details ?? "", when: extra.when ?? null, deadline: null, starred: extra.starred ?? false, repeat: extra.repeat ?? null },
  });
  return (out as { Task: string }).Task;
}

const daily: RepeatRule = { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" };
const pad = (n: number) => String(n).padStart(2, "0");
const ymd = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
const row = (scope: Locator, title: string) => rows(scope).filter({ hasText: title });
const snack = (page: Page, text: string) => page.getByTestId("snackbar").filter({ hasText: text });

test("add task inline with Enter chaining", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("One");
  await page.keyboard.press("Enter");
  // A fresh, empty editor is open and focused.
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await expect(page.getByPlaceholder("Title")).toHaveValue("");
  await page.keyboard.type("Two");
  await page.keyboard.press("Enter");
  await expect(rowTitles(c)).toHaveText(["Two", "One"]);
  // Clicking outside with a title saves; an empty title cancels.
  await page.keyboard.type("Three");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText(["Three", "Two", "One"]);
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await c.getByRole("button", { name: "Add a task" }).click();
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await c.getByTestId("card-title").click();
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(rows(c)).toHaveCount(3);
});

test("today and tomorrow chips set the date", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("Dated");
  await page.getByRole("button", { name: "Tomorrow", exact: true }).click();
  await page.keyboard.press("Enter");
  await c.getByTestId("card-title").click();
  await expect(row(c, "Dated").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Tomorrow");
  await row(c, "Dated").getByTestId("task-title").click();
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await c.getByTestId("card-title").click();
  await expect(row(c, "Dated").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
});

test("edit inline title and details", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Edit me");
  const c = card(page);
  await rowTitles(c).first().click();
  const title = page.getByPlaceholder("Title");
  await expect(title).toHaveValue("Edit me");
  // The title is selected, so typing replaces it.
  await page.keyboard.type("Edited");
  await page.getByPlaceholder("Details").fill("Some notes");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText(["Edited"]);
  await expect(row(c, "Edited")).toContainText("Some notes");
  await rowTitles(c).first().click();
  await expect(page.getByPlaceholder("Details")).toHaveValue("Some notes");
  // An emptied title cancels the edit and keeps the old title.
  await title.fill("");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText(["Edited"]);
});

test("complete and undo", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Finish me");
  const c = card(page);
  await row(c, "Finish me").getByRole("button", { name: "Mark complete" }).click();
  await expect(rows(c)).toHaveCount(0);
  await expect(snack(page, "Task completed")).toBeVisible();
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  await expect(rowTitles(c)).toHaveText(["Finish me"]);
});

test("one snackbar at a time and it hides itself", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Alpha");
  await addTask(page, "Bravo");
  const c = card(page);
  await row(c, "Alpha").getByRole("button", { name: "Mark complete" }).click();
  await row(c, "Bravo").getByRole("button", { name: "Mark complete" }).click();
  await expect(page.getByTestId("snackbar")).toHaveCount(1);
  await expect(page.getByTestId("snackbar")).toBeHidden({ timeout: 9000 });
});

test("completed section collapsed with count", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "First");
  await addTask(page, "Second");
  const c = card(page);
  await expect(c.getByRole("button", { name: /Completed/ })).toHaveCount(0);
  await row(c, "First").getByRole("button", { name: "Mark complete" }).click();
  await row(c, "Second").getByRole("button", { name: "Mark complete" }).click();
  const toggle = c.getByRole("button", { name: "Completed (2)" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(rows(c)).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(rows(c)).toHaveCount(2);
  await expect(row(c, "First")).toContainText(/Completed: \w{3}, \w{3} \d+/);
  await expect(row(c, "First").getByTestId("task-title")).toHaveCSS("text-decoration-line", "none");
  // Unchecking brings it back with an Undo-able message.
  await row(c, "First").getByRole("button", { name: "Mark incomplete" }).click();
  await expect(snack(page, "Task marked uncompleted")).toBeVisible();
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
  // The delete button removes a completed task for good.
  await row(c, "Second").hover();
  await row(c, "Second").getByRole("button", { name: "Delete task" }).click();
  await expect(c.getByRole("button", { name: /Completed/ })).toHaveCount(0);
});

test("repeating task completes with reappear message and Next chip", async ({ freshPage: page }) => {
  await openApp(page);
  const today = ymd(new Date());
  await addTask(page, "Water plants", { when: { AllDay: today }, repeat: daily });
  const c = card(page);
  await expect(row(c, "Water plants").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
  await row(c, "Water plants").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed and will reappear on its next scheduled day")).toBeVisible();
  await expect(rows(c)).toHaveCount(0);
  await c.getByRole("button", { name: "Completed (1)" }).click();
  await expect(row(c, "Water plants").getByTestId("next-chip").getByTestId("chip-label")).toHaveText("Next: Tomorrow");
});

test("successor appears after midnight", async ({ freshPage: page }) => {
  const at = (h: number, m: number, d = 3) => new Date(2026, 11, d, h, m);
  // The worker has its own clock that page.clock cannot reach: shift it with the test hook.
  // Note: `testNow` re-runs the day check itself, so this exercises checkDay (the rollover logic),
  // not the midnight timer that triggers it in real use.
  const setNow = async (d: Date) => {
    await page.clock.setFixedTime(d);
    await page.evaluate(() => window.__prio!.call({ op: "testNow", ms: Date.now() }));
  };
  await page.clock.setFixedTime(at(23, 59));
  await openApp(page);
  await setNow(at(23, 59));
  await addTask(page, "Daily", { when: { AllDay: "2026-12-03" }, repeat: daily });
  const c = card(page);
  await expect(row(c, "Daily").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
  await row(c, "Daily").getByRole("button", { name: "Mark complete" }).click();
  await expect(rows(c)).toHaveCount(0);
  await setNow(at(0, 1, 4));
  await expect(rowTitles(c)).toHaveText(["Daily"]);
  await expect(row(c, "Daily").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
});

test("uncheck subtask under completed parent promotes it", async ({ freshPage: page }) => {
  await openApp(page);
  const parent = await addTask(page, "Parent");
  await addTask(page, "Child", { parent });
  const c = card(page);
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "1");
  await row(c, "Parent").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "2 tasks completed")).toBeVisible();
  await expect(rows(c)).toHaveCount(0);
  await c.getByRole("button", { name: "Completed (2)" }).click();
  // Completed subtasks show flat.
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "0");
  await row(c, "Child").getByRole("button", { name: "Mark incomplete" }).click();
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
  await expect(rows(c).filter({ hasText: "Child" })).toHaveAttribute("data-depth", "0");
  await expect(rows(c).filter({ hasText: "Parent" })).toHaveCount(1);
});

test("star toggles and Starred card shows it", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Pin me");
  await addTask(page, "Not pinned");
  const c = card(page);
  const star = row(c, "Pin me").getByRole("button", { name: "Star task" });
  await row(c, "Pin me").hover();
  await star.click();
  await expect(star).toHaveAttribute("aria-pressed", "true");

  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  const s = card(page, "Starred");
  await expect(rowTitles(s)).toHaveText(["Pin me"]);
  await s.getByRole("button", { name: "Add a starred task" }).click();
  await page.getByPlaceholder("Title").fill("Born starred");
  await page.keyboard.press("Enter");
  await s.getByTestId("card-title").click();
  // (Order among tasks starred within the same second is not defined.)
  await expect(rowTitles(s)).toHaveCount(2);
  await expect(row(s, "Born starred")).toBeVisible();
  await expect(row(s, "Pin me")).toBeVisible();

  await row(s, "Pin me").getByRole("button", { name: "Star task" }).click();
  await expect(rowTitles(s)).toHaveText(["Born starred"]);
});

test("empty states", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await expect(c.getByText("No tasks yet")).toBeVisible();
  await addTask(page, "Only one");
  await expect(c.getByText("No tasks yet")).toHaveCount(0);
  await row(c, "Only one").getByRole("button", { name: "Mark complete" }).click();
  await expect(c.getByText("All tasks complete")).toBeVisible();
  await expect(c.getByText("Nice work!")).toBeVisible();
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  await expect(card(page, "Starred").getByText("No starred tasks")).toBeVisible();
});

test("long and unicode titles", async ({ freshPage: page }) => {
  await openApp(page);
  const unit = "Wrap \u{1F680}\u{1F468}‍\u{1F469}‍\u{1F467} שלום עולם مرحبا " + "x".repeat(30) + " ";
  let title = "";
  while (title.length + unit.length <= 490) title += unit;
  title += "y".repeat(500 - title.length);
  expect(title.length).toBe(500);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill(title);
  await page.keyboard.press("Enter");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText([title]);
  const fits = await page.evaluate(() => {
    const section = document.querySelector('[data-testid="list-card"]')!;
    const t = document.querySelector('[data-testid="task-title"]')!.getBoundingClientRect();
    const s = section.getBoundingClientRect();
    return {
      pageScroll: document.documentElement.scrollWidth > document.documentElement.clientWidth,
      cardScroll: section.scrollWidth > section.clientWidth,
      inside: t.right <= s.right + 0.5 && t.left >= s.left - 0.5,
      lines: t.height,
    };
  });
  expect(fits.pageScroll).toBe(false);
  expect(fits.cardScroll).toBe(false);
  expect(fits.inside).toBe(true);
  expect(fits.lines).toBeGreaterThan(40); // wrapped onto several lines
  // Still editable.
  await rowTitles(c).first().click();
  await expect(page.getByPlaceholder("Title")).toHaveValue(title);
  await page.getByPlaceholder("Title").press("End");
  await page.keyboard.type("!");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText([title + "!"]);
});

test("testNow rejects a non-finite time", async ({ freshPage: page }) => {
  await openApp(page);
  await expect(page.evaluate(() => window.__prio!.call({ op: "testNow", ms: Number.NaN }))).rejects.toThrow(/finite/);
  await expect(page.evaluate(() => window.__prio!.call({ op: "testNow", ms: Number.POSITIVE_INFINITY }))).rejects.toThrow(/finite/);
  // A valid shift still works, and null restores the real clock.
  await page.evaluate(() => window.__prio!.call({ op: "testNow", ms: Date.now() }));
  await page.evaluate(() => window.__prio!.call({ op: "testNow", ms: null }));
});

test("Undo in the snackbar while an editor is open undoes the toast and keeps the editor", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Other");
  await addTask(page, "Finished");
  const c = card(page);
  await row(c, "Finished").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed")).toBeVisible();
  await rowTitles(c).filter({ hasText: "Other" }).click();
  await page.getByPlaceholder("Title").fill("Other, unsaved");
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  // The completion is undone; the editor was neither saved nor closed.
  await expect(rowTitles(c)).toHaveText(["Finished"]); // Other is in its editor, not a row
  await expect(page.getByPlaceholder("Title")).toHaveValue("Other, unsaved");
  const view = await page.evaluate(() => window.__prio!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(view.open.map((n) => n.task.title).sort()).toEqual(["Finished", "Other"]);
});

test("saving an edit does not revert a field that changed meanwhile", async ({ freshPage: page }) => {
  await openApp(page);
  const id = await addTask(page, "Zed");
  const c = card(page);
  await rowTitles(c).first().click();
  // A change arrives (as from sync) while the editor is open.
  await exec(page, { UpdateTask: { id, patch: { details: "from elsewhere" } } });
  await page.keyboard.type("Zed 2");
  await c.getByTestId("card-title").click();
  await expect(rowTitles(c)).toHaveText(["Zed 2"]);
  await expect(row(c, "Zed 2")).toContainText("from elsewhere");
});

test("a failed save keeps the editor and the typed text", async ({ freshPage: page }) => {
  await openApp(page);
  const id = await addTask(page, "Due");
  const c = card(page);
  await rowTitles(c).first().click();
  await page.getByPlaceholder("Title").fill("Due, renamed");
  // A repeat is only a draft in the date picker's repeat dialog; the save sends it.
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await picker.getByRole("button", { name: "Repeat" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Done" }).click();
  await picker.getByRole("button", { name: "Done" }).click();
  // Meanwhile a deadline arrives (as from sync); a task with a deadline cannot repeat, so the core refuses the save.
  await exec(page, { UpdateTask: { id, patch: { deadline: ymd(new Date()) } } });
  await c.getByTestId("card-title").click();
  await expect(snack(page, "deadline")).toBeVisible();
  await expect(page.getByPlaceholder("Title")).toHaveValue("Due, renamed");
});

test("repeat dialog shows error and stays open", async ({ freshPage: page }) => {
  await openApp(page);
  // A task with a deadline cannot repeat: the core refuses.
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Due", details: "", when: { AllDay: ymd(new Date()) }, deadline: ymd(new Date()), starred: false, repeat: null } });
  const c = card(page);
  await rowTitles(c).first().click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog.getByRole("alert")).toContainText("deadline");
  await expect(dialog).toBeVisible();
  // Cancel leaves the editor open; nothing was saved.
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByPlaceholder("Title")).toHaveValue("Due");
});

test("Don't repeat after setting a repeat removes it on save", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Water", { when: { AllDay: ymd(new Date()) } });
  const c = card(page);
  await rowTitles(c).first().click();
  const repeat = page.getByRole("button", { name: "Repeat", exact: true });
  await repeat.click();
  await page.getByRole("dialog").getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // Reopen and remove it, then save the editor: the draft model means nothing was written before this.
  await repeat.click();
  await page.getByRole("dialog").getByRole("button", { name: "Don't repeat" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await c.getByTestId("card-title").click();
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(row(c, "Water").getByTestId("date-chip")).toBeVisible();
  const view = await page.evaluate(() => window.__prio!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(view.open[0].task.repeat).toBeNull();
});

test("Don't repeat on a task that already repeats removes the repeat on save", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Water", { when: { AllDay: ymd(new Date()) }, repeat: daily });
  const c = card(page);
  await rowTitles(c).first().click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Don't repeat" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await c.getByTestId("card-title").click();
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  const view = await page.evaluate(() => window.__prio!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(view.open[0].task.repeat).toBeNull();
});

test("the date picker's repeat dialog shows the core's error and stays open", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Due", details: "", when: { AllDay: ymd(new Date()) }, deadline: ymd(new Date()), starred: false, repeat: null } });
  await rowTitles(card(page)).first().click();
  await page.getByRole("button", { name: "Set date and time" }).click();
  await page.getByTestId("datetime-picker").getByRole("button", { name: "Repeat" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog.getByRole("alert")).toContainText("deadline");
  await expect(dialog).toBeVisible();
});

test("Cancel in the repeat dialog changes nothing", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Water", { when: { AllDay: ymd(new Date()) } });
  const c = card(page);
  await rowTitles(c).first().click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await c.getByTestId("card-title").click();
  const view = await page.evaluate(() => window.__prio!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(view.open[0].task.repeat).toBeNull();
});

test("the title is single-line: Shift+Enter leaves edit mode instead of inserting a line", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("ab");
  await page.keyboard.press("Shift+Enter");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(rowTitles(c)).toHaveText(["ab"]);
});

test("two quick Enter presses add two tasks", async ({ freshPage: page }) => {
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  const title = page.getByPlaceholder("Title");
  await title.fill("Quick one");
  // Enter saves and opens the next editor; keys typed before that editor exists would go nowhere, so wait for it
  // (as the chaining test does) and then type and press Enter at once, while the first save may still be in flight.
  await page.keyboard.press("Enter");
  await expect(title).toHaveValue("");
  await expect(title).toBeFocused();
  await page.keyboard.type("Quick two");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter"); // a second Enter on the empty editor adds nothing
  await page.keyboard.press("Escape");
  await expect(rowTitles(c)).toHaveText(["Quick two", "Quick one"]);
  await expect(rows(c)).toHaveCount(2);
});

test("a list card keeps its size between empty and filled", async ({ freshPage: page }) => {
  await openApp(page);
  const c = page.getByTestId("list-card").first();
  const empty = (await c.boundingBox())!;
  await addTask(page, "A fairly long title that would widen a card if its width followed its content, repeated to be sure");
  await expect(rows(card(page))).toHaveCount(1);
  const filled = (await c.boundingBox())!;
  expect(filled.width).toBe(empty.width);
  expect(filled.x).toBe(empty.x);
  expect(filled.y).toBe(empty.y);
  const header = (await c.locator("[data-card-header]").boundingBox())!;
  await addTask(page, "Another");
  await expect(rows(card(page))).toHaveCount(2);
  expect((await c.locator("[data-card-header]").boundingBox())!.height).toBe(header.height);
  expect((await c.boundingBox())!.width).toBe(empty.width);
});
