import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListView } from "../src/core/generated/ListView";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

type Extra = { parent?: string | null; when?: When | null; deadline?: string | null; repeat?: RepeatRule | null; list?: "MyTasks" | { Named: string } };

async function addTask(page: Page, title: string, extra: Extra = {}): Promise<string> {
  const out = await exec(page, {
    AddTask: { list: extra.list ?? "MyTasks", parent: extra.parent ?? null, title, details: "", when: extra.when ?? null, deadline: extra.deadline ?? null, starred: false, repeat: extra.repeat ?? null },
  });
  return (out as { Task: string }).Task;
}

const daily: RepeatRule = { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" };
const pad = (n: number) => String(n).padStart(2, "0");
const ymd = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const inDays = (n: number) => {
  const d = new Date();
  d.setDate(d.getDate() + n);
  return d;
};

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
// Match the title exactly: row text also holds icon ligature names ("check", "more_vert", ...).
const row = (scope: Locator, title: string) => rows(scope).filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const snack = (page: Page, text: string) => page.getByTestId("snackbar").filter({ hasText: text });

/** Resolves once the element's box has not moved for a few frames (Playwright's own "stable" check, which a forced action skips). */
const settled = (target: Locator) =>
  target.evaluate(
    (el) =>
      new Promise<void>((resolve) => {
        let last = "";
        let same = 0;
        const tick = () => {
          const r = el.getBoundingClientRect();
          const now = `${r.x},${r.y},${r.width},${r.height}`;
          same = now === last ? same + 1 : 0;
          last = now;
          if (same >= 3) resolve();
          else requestAnimationFrame(tick);
        };
        tick();
      }),
  );

async function taskMenu(page: Page, scope: Locator, title: string) {
  const r = row(scope, title);
  await r.hover();
  await r.getByRole("button", { name: "Task options" }).click();
  return page.getByRole("menu");
}

async function listMenu(page: Page, name = "My Tasks") {
  await card(page, name).getByRole("button", { name: "List options" }).click();
  return page.getByRole("menu");
}

test("add deadline shows Due chip and deadline sort orders by it", async ({ freshPage: page }) => {
  await openApp(page);
  // Added Sooner, None, Later: My order shows them reversed.
  await addTask(page, "Sooner");
  await addTask(page, "None");
  await addTask(page, "Later");
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["Later", "None", "Sooner"]);

  await (await taskMenu(page, c, "Sooner")).getByRole("menuitem", { name: "Add deadline" }).click();
  const picker = page.getByTestId("deadline-picker");
  await picker.getByRole("gridcell", { name: String(new Date().getDate()), exact: true }).click();
  await picker.getByRole("button", { name: "Done" }).click();
  await expect(row(c, "Sooner").getByTestId("deadline-chip").getByTestId("chip-label")).toHaveText("Due today");

  await (await taskMenu(page, c, "Later")).getByRole("menuitem", { name: "Add deadline" }).click();
  await page.getByTestId("deadline-picker").getByRole("button", { name: "Next month" }).click();
  // Wait for the month slide to finish: one "15" left.
  const fifteenth = page.getByTestId("deadline-picker").getByRole("gridcell", { name: "15", exact: true });
  await expect(fifteenth).toHaveCount(1);
  await fifteenth.click();
  await page.getByTestId("deadline-picker").getByRole("button", { name: "Done" }).click();
  await expect(row(c, "Later").getByTestId("deadline-chip").getByTestId("chip-label")).toHaveText(/^Due /);

  await (await listMenu(page)).getByRole("menuitemradio", { name: "Deadline" }).click();
  await expect(rowTitles(c)).toHaveText(["Sooner", "Later", "None"]);
});

test("deadline picker Cancel changes nothing", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Plain");
  const c = card(page);
  await (await taskMenu(page, c, "Plain")).getByRole("menuitem", { name: "Add deadline" }).click();
  await page.getByTestId("deadline-picker").getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByTestId("deadline-picker")).toHaveCount(0);
  await expect(row(c, "Plain").getByTestId("deadline-chip")).toHaveCount(0);
});

test("repeating task menu has no deadline or subtask item", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Plain");
  await addTask(page, "Repeats", { when: { AllDay: ymd(new Date()) }, repeat: daily });
  const c = card(page);
  // Repeats was added last, so it is first: no Move to top either.
  let menu = await taskMenu(page, c, "Repeats");
  await expect(menu.getByRole("menuitem", { name: "Delete" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Add deadline" })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: "Add a subtask" })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: "Move to top" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  // A plain top-level task offers all of them; it is second, so Move to top shows.
  menu = await taskMenu(page, c, "Plain");
  await expect(menu.getByRole("menuitem", { name: "Add deadline" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Add a subtask" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Move to top" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Unindent" })).toHaveCount(0);
});

test("move to top", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "A");
  await addTask(page, "B");
  await addTask(page, "C");
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["C", "B", "A"]);
  await (await taskMenu(page, c, "A")).getByRole("menuitem", { name: "Move to top" }).click();
  await expect(rowTitles(c)).toHaveText(["A", "C", "B"]);
  // Now first: no Move to top.
  await expect(await taskMenu(page, c, "A")).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Move to top" })).toHaveCount(0);
});

test("add a subtask from the menu, then unindent it", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Parent");
  const c = card(page);
  await (await taskMenu(page, c, "Parent")).getByRole("menuitem", { name: "Add a subtask" }).click();
  await page.getByPlaceholder("Title").fill("Child");
  await page.keyboard.press("Enter");
  // Enter chains: another subtask editor opens; an empty click away discards it.
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await c.getByTestId("card-title").click();
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "1");
  // A subtask has no Add a subtask and no repeat; it can be unindented.
  const menu = await taskMenu(page, c, "Child");
  await expect(menu.getByRole("menuitem", { name: "Add a subtask" })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Unindent" }).click();
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "0");
  await expect(rowTitles(c)).toHaveText(["Parent", "Child"]);
});

test("move task to another list carries subtasks", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  const parent = await addTask(page, "Parent");
  await addTask(page, "Child", { parent });
  await addTask(page, "Stay");
  const mine = card(page);
  const errands = card(page, "Errands");
  const menu = await taskMenu(page, mine, "Parent");
  await expect(menu.getByRole("menuitemradio", { name: "My Tasks" })).toHaveAttribute("aria-checked", "true");
  await menu.getByRole("menuitemradio", { name: "Errands" }).click();
  await expect(snack(page, "Task moved to Errands")).toBeVisible();
  await expect(rowTitles(mine)).toHaveText(["Stay"]);
  await expect(rowTitles(errands)).toHaveText(["Parent", "Child"]);
  await expect(row(errands, "Child")).toHaveAttribute("data-depth", "1");
  // Undo puts it back.
  await snack(page, "Task moved to Errands").getByRole("button", { name: "Undo" }).click();
  await expect(rowTitles(errands)).toHaveCount(0);
  await expect(rowTitles(mine)).toHaveText(["Stay", "Parent", "Child"]);
});

test("moving a subtask alone makes it top-level in the other list", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  const parent = await addTask(page, "Parent");
  await addTask(page, "Child", { parent });
  const errands = card(page, "Errands");
  await (await taskMenu(page, card(page), "Child")).getByRole("menuitemradio", { name: "Errands" }).click();
  await expect(row(errands, "Child")).toHaveAttribute("data-depth", "0");
  await expect(rowTitles(card(page))).toHaveText(["Parent"]);
});

test("new list from the task menu creates the list and moves the task", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Wanderer");
  const menu = await taskMenu(page, card(page), "Wanderer");
  await menu.getByRole("menuitem", { name: "New list" }).click();
  await page.getByLabel("Enter name").fill("Fresh");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(snack(page, "Task moved to Fresh")).toBeVisible();
  await expect(rowTitles(card(page, "Fresh"))).toHaveText(["Wanderer"]);
  await expect(rows(card(page))).toHaveCount(0);
});

test("delete from the task menu", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Doomed");
  const c = card(page);
  await (await taskMenu(page, c, "Doomed")).getByRole("menuitem", { name: "Delete" }).click();
  await expect(snack(page, "Task deleted")).toBeVisible();
  await expect(rows(c)).toHaveCount(0);
});

test("rename and delete list with confirm", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await addTask(page, "Buy milk", { list: { Named: "Errands" } });
  await expect(card(page, "Errands")).toBeVisible();

  await (await listMenu(page, "Errands")).getByRole("menuitem", { name: "Rename list" }).click();
  const field = page.getByLabel("Enter name");
  await expect(field).toHaveValue("Errands");
  await field.fill("Chores");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(card(page, "Chores")).toBeVisible();
  await expect(card(page, "Errands")).toHaveCount(0);

  await (await listMenu(page, "Chores")).getByRole("menuitem", { name: "Delete list" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("Delete this list?")).toBeVisible();
  await expect(dialog.getByText("All tasks in this list will be permanently deleted")).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(card(page, "Chores")).toBeVisible();

  await (await listMenu(page, "Chores")).getByRole("menuitem", { name: "Delete list" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect(card(page, "Chores")).toHaveCount(0);
  await expect(page.getByRole("list", { name: "Lists" }).getByText("Chores")).toHaveCount(0);
});

test("move list to first position", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  const names = page.getByTestId("card-title");
  await expect(names).toHaveText(["My Tasks", "Errands"]);
  // The first list has no such item.
  expect(await (await listMenu(page, "My Tasks")).getByRole("menuitem", { name: "Move list to first position" }).count()).toBe(0);
  await page.keyboard.press("Escape");
  await (await listMenu(page, "Errands")).getByRole("menuitem", { name: "Move list to first position" }).click();
  await expect(names).toHaveText(["Errands", "My Tasks"]);
});

test("my tasks cannot be deleted", async ({ freshPage: page }) => {
  await openApp(page);
  const menu = await listMenu(page);
  const del = menu.getByRole("menuitem", { name: /Delete list/ });
  await expect(del).toHaveAttribute("aria-disabled", "true");
  await expect(menu.getByText("Default list can't be deleted")).toBeVisible();
  // A forced click lands on the coordinates measured now. While the menu is still growing in, the item is smaller
  // and elsewhere, so the click can hit "Rename list" instead: let the transition finish first.
  await settled(del);
  await del.click({ force: true });
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(card(page)).toBeVisible();
});

test("each sort mode orders rows", async ({ freshPage: page }) => {
  await openApp(page);
  // Insertion order Charlie, Alpha, Bravo: My order is the reverse.
  const charlie = await addTask(page, "Charlie", { when: { AllDay: ymd(inDays(2)) } });
  await addTask(page, "Alpha", { when: { AllDay: ymd(inDays(1)) }, deadline: ymd(inDays(9)) });
  await addTask(page, "Bravo", { deadline: ymd(inDays(5)) });
  await exec(page, { UpdateTask: { id: charlie, patch: { starred: true } } });
  const c = card(page);
  const sortBy = async (label: string) => {
    await (await listMenu(page)).getByRole("menuitemradio", { name: label }).click();
  };
  await expect(rowTitles(c)).toHaveText(["Bravo", "Alpha", "Charlie"]);
  await sortBy("Date");
  await expect(rowTitles(c)).toHaveText(["Alpha", "Charlie", "Bravo"]);
  await sortBy("Deadline");
  await expect(rowTitles(c)).toHaveText(["Bravo", "Alpha", "Charlie"]);
  await sortBy("Starred recently");
  await expect(rowTitles(c)).toHaveText(["Charlie", "Bravo", "Alpha"]);
  await sortBy("Title");
  await expect(rowTitles(c)).toHaveText(["Alpha", "Bravo", "Charlie"]);
  await sortBy("My order");
  await expect(rowTitles(c)).toHaveText(["Bravo", "Alpha", "Charlie"]);
  // The current sort is checked.
  await expect((await listMenu(page)).getByRole("menuitemradio", { name: "My order" })).toHaveAttribute("aria-checked", "true");
});

test("delete all completed", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "One");
  await addTask(page, "Two");
  await addTask(page, "Open");
  const c = card(page);
  // Disabled while nothing is completed.
  await expect((await listMenu(page)).getByRole("menuitem", { name: "Delete all completed tasks" })).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  await row(c, "One").getByRole("button", { name: "Mark complete" }).click();
  await row(c, "Two").getByRole("button", { name: "Mark complete" }).click();
  await expect(c.getByRole("button", { name: "Completed (2)" })).toBeVisible();
  await (await listMenu(page)).getByRole("menuitem", { name: "Delete all completed tasks" }).click();
  await expect(c.getByRole("button", { name: /Completed/ })).toHaveCount(0);
  await expect(rowTitles(c)).toHaveText(["Open"]);
  await expect(snack(page, "Completed tasks deleted")).toBeVisible();
  await snack(page, "Completed tasks deleted").getByRole("button", { name: "Undo" }).click();
  await expect(c.getByRole("button", { name: "Completed (2)" })).toBeVisible();
});

test("create dialog creates timed repeating task in chosen list", async ({ freshPage: page }) => {
  // Thursday 2026-12-03, 17:50: the default time is the next half hour, 6:00 PM. The worker too, or the repeat is missed.
  const now = new Date(2026, 11, 3, 17, 50);
  await page.clock.setFixedTime(now);
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), now.getTime());
  await exec(page, { CreateList: { name: "Errands" } });
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: "Date" })).toHaveText("December 3");
  await expect(dialog.getByRole("combobox", { name: "Time" })).toHaveValue("6:00 PM");
  const save = dialog.getByRole("button", { name: "Save" });
  await expect(save).toBeDisabled();
  await dialog.getByPlaceholder("Add title").fill("Standup");
  await expect(save).toBeEnabled();
  await dialog.getByRole("combobox", { name: "Repeat" }).click();
  await page.getByRole("option", { name: "Weekly on Thursday" }).click();
  await dialog.getByRole("combobox", { name: "List" }).click();
  await page.getByRole("option", { name: "Errands" }).click();
  await dialog.getByPlaceholder("Add description").fill("Daily sync");
  await save.click();
  await expect(dialog).toHaveCount(0);

  const errands = card(page, "Errands");
  await expect(row(errands, "Standup").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today, 6:00 PM");
  const view = await page.evaluate(() => window.__velvet!.call<ListView>({ op: "listView", key: { Named: "Errands" } }));
  const task = view.open[0].task;
  expect(task).toMatchObject({
    title: "Standup",
    details: "Daily sync",
    when: { At: new Date(2026, 11, 3, 18, 0).toISOString().replace(".000Z", "Z") },
    repeat: { freq: "Weekly", interval: 1, weekdays: ["Thu"], monthly: null, end: "Never" },
  });
});

test("create dialog: all day hides the time, a typed time is accepted", async ({ freshPage: page }) => {
  await page.clock.setFixedTime(new Date(2026, 11, 3, 17, 50));
  await openApp(page);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const dialog = page.getByRole("dialog");
  const time = dialog.getByRole("combobox", { name: "Time" });
  await time.fill("7:15pm");
  await dialog.getByPlaceholder("Add title").click();
  await expect(time).toHaveValue("7:15 PM");
  await dialog.getByLabel("All day").check();
  await expect(time).toHaveCount(0);
  await dialog.getByPlaceholder("Add title").fill("All day thing");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(row(card(page), "All day thing").getByTestId("chip-label")).toHaveText("Today");
});

test("create dialog: Enter in the time field saves with the typed time", async ({ freshPage: page }) => {
  await page.clock.setFixedTime(new Date(2026, 11, 3, 17, 50));
  await openApp(page);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByPlaceholder("Add title").fill("Typed time");
  await dialog.getByRole("combobox", { name: "Time" }).fill("7:15pm");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(row(card(page), "Typed time").getByTestId("chip-label")).toHaveText("Today, 7:15 PM");
});

test("repeat dialog roundtrip for monthly nth weekday ending after 3", async ({ freshPage: page }) => {
  // Dec 3 2026 is the 1st Thursday of its month. The worker's clock too, or the repeat is missed.
  const now = new Date(2026, 11, 3, 17, 50);
  await page.clock.setFixedTime(now);
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), now.getTime());
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByPlaceholder("Add title").fill("Book club");
  await dialog.getByRole("combobox", { name: "Repeat" }).click();
  await page.getByRole("option", { name: "Custom…" }).click();

  const repeat = page.getByTestId("repeat-dialog");
  await expect(repeat.getByRole("spinbutton", { name: "Repeat interval" })).toHaveValue("1");
  await repeat.getByRole("combobox", { name: "Repeat unit" }).click();
  await page.getByRole("option", { name: "month" }).click();
  await repeat.getByRole("combobox", { name: "Monthly repeat by" }).click();
  await page.getByRole("option", { name: "Monthly on the 1st Thursday" }).click();
  await repeat.getByRole("radio", { name: "After" }).check();
  await repeat.getByRole("spinbutton", { name: "Occurrences" }).fill("3");
  await page.getByRole("dialog").filter({ has: repeat }).getByRole("button", { name: "Done" }).click();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toHaveCount(0);

  const rule = { freq: "Monthly", interval: 1, weekdays: [], monthly: { NthWeekday: { n: 1, weekday: "Thu" } }, end: { After: 3 } };
  const stored = () => page.evaluate(() => window.__velvet!.call<ListView>({ op: "listView", key: "MyTasks" })).then((v) => v.open[0].task.repeat);
  expect(await stored()).toEqual(rule);

  // Reopen it from the inline editor: the dialog shows what was stored, and Done keeps it as it was.
  const c = card(page);
  await row(c, "Book club").getByTestId("task-title").click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  const again = page.getByTestId("repeat-dialog");
  await expect(again.getByRole("spinbutton", { name: "Repeat interval" })).toHaveValue("1");
  await expect(again.getByRole("combobox", { name: "Repeat unit" })).toHaveText("month");
  await expect(again.getByRole("combobox", { name: "Monthly repeat by" })).toHaveText("Monthly on the 1st Thursday");
  await expect(again.getByRole("radio", { name: "After" })).toBeChecked();
  await expect(again.getByRole("spinbutton", { name: "Occurrences" })).toHaveValue("3");
  await page.getByRole("dialog").filter({ has: again }).getByRole("button", { name: "Done" }).click();
  await c.getByTestId("card-title").click();
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  expect(await stored()).toEqual(rule);
});

test("weekly repeat with weekday toggles from the inline editor", async ({ freshPage: page }) => {
  await openApp(page);
  // A fixed Thursday: switching to Weekly pre-selects the date's weekday, so on a Monday
  // or Wednesday the clicks below would turn that day off again.
  await addTask(page, "Gym", { when: { AllDay: "2026-12-03" } });
  const c = card(page);
  await row(c, "Gym").getByTestId("task-title").click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  const repeat = page.getByTestId("repeat-dialog");
  await repeat.getByRole("combobox", { name: "Repeat unit" }).click();
  await page.getByRole("option", { name: "week" }).click();
  await repeat.getByRole("button", { name: "Monday" }).click();
  await repeat.getByRole("button", { name: "Wednesday" }).click();
  await page.getByRole("dialog").filter({ has: repeat }).getByRole("button", { name: "Done" }).click();
  await c.getByTestId("card-title").click();
  // The save is asynchronous: wait for it to land.
  await expect
    .poll(async () => {
      const view = await page.evaluate(() => window.__velvet!.call<ListView>({ op: "listView", key: "MyTasks" }));
      return view.open[0].task.repeat;
    })
    .toMatchObject({ freq: "Weekly", weekdays: expect.arrayContaining(["Mon", "Wed"]) });
  await expect(row(c, "Gym").getByTestId("date-chip")).toBeVisible();
});

test("date and time picker sets a timed date", async ({ freshPage: page }) => {
  await page.clock.setFixedTime(new Date(2026, 11, 3, 17, 50));
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("Dentist");
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await picker.getByRole("gridcell", { name: "10", exact: true }).click();
  await picker.getByRole("combobox", { name: "Set time" }).fill("9:30am");
  await picker.getByRole("button", { name: "Done" }).click();
  await expect(picker).toHaveCount(0);
  // Focus is back in the title, so Enter saves.
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await page.keyboard.press("Enter");
  await c.getByTestId("card-title").click();
  await expect(row(c, "Dentist").getByTestId("chip-label")).toHaveText("Thu, Dec 10, 9:30 AM");
});

test("print list hides everything but the card", async ({ freshPage: page }) => {
  await page.addInitScript(() => {
    // Headless browsers have no print dialog: record the call instead.
    (window as unknown as { __printed: number }).__printed = 0;
    window.print = () => {
      (window as unknown as { __printed: number }).__printed++;
    };
  });
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await addTask(page, "Buy milk", { list: { Named: "Errands" } });
  await addTask(page, "Mine");
  await (await listMenu(page, "Errands")).getByRole("menuitem", { name: "Print list" }).click();
  expect(await page.evaluate(() => (window as unknown as { __printed: number }).__printed)).toBe(1);

  await page.emulateMedia({ media: "print" });
  await expect(card(page, "Errands")).toBeVisible();
  await expect(row(card(page, "Errands"), "Buy milk")).toBeVisible();
  await expect(card(page, "My Tasks")).toBeHidden();
  await expect(page.getByRole("navigation", { name: "Sidebar" })).toBeHidden();
  await expect(page.getByRole("banner")).toBeHidden();
  await expect(card(page, "Errands").getByRole("button", { name: "List options" })).toBeHidden();

  // After printing the mark goes away.
  await page.evaluate(() => window.dispatchEvent(new Event("afterprint")));
  await expect(card(page, "My Tasks")).toBeVisible();
  await page.emulateMedia({ media: "screen" });
});
