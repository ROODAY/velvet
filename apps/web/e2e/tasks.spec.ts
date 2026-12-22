import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListView } from "../src/core/generated/ListView";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import type { When } from "../src/core/generated/When";
import { cliJoin, expect, openApp, settle, syncTarget, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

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

test("a task added with Enter during a slow sync looks the same until its row takes its place", async ({ freshPage: page }) => {
  // The save waits for the sync under way. Each sync request takes 1.5 s once `slow` is set; Playwright sees the
  // engine's requests only from a dedicated worker, the app's fallback without SharedWorker.
  let slow = false;
  let inFlight!: () => void;
  const slowStarted = new Promise<void>((r) => (inFlight = r));
  await page.addInitScript(() => delete (window as unknown as { SharedWorker?: unknown }).SharedWorker);
  await page.route("**/sync/**", async (route) => {
    if (slow) {
      inFlight();
      await new Promise((r) => setTimeout(r, 1500));
    }
    const u = new URL(route.request().url());
    const response = await route.fetch({ url: syncTarget + u.pathname.replace(/^\/sync/, "") + u.search, maxRedirects: 0 }).catch(() => null);
    if (response) await route.fulfill({ response }).catch(() => {});
    else await route.abort().catch(() => {});
  });
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Title").fill("New one");
  slow = true;
  void page.evaluate(() => window.__velvet!.call({ op: "sync" })).catch(() => {});
  await slowStarted;
  await page.keyboard.press("Enter");
  /** The typed title's look: its box's height and its opacity as drawn (the product of its ancestors'). */
  const look = (sel: string) =>
    page.locator(sel).filter({ has: page.getByText("New one", { exact: true }) }).evaluate((el) => {
      let opacity = 1;
      for (let n: Element | null = el; n; n = n.parentElement) opacity *= Number(getComputedStyle(n).opacity);
      return { height: el.getBoundingClientRect().height, opacity };
    });
  const saving = await look("[data-testid=saving-task]");
  await expect(rowTitles(c)).toHaveText(["New one"]);
  expect(saving).toEqual(await look("[data-testid=task-row]"));
  await page.unrouteAll({ behavior: "ignoreErrors" });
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

test("completing a task deleted elsewhere says so in words", async ({ freshPage: page }) => {
  // The engine's change events don't reach the page while held: its rows stay as they were, as when another device's
  // delete has come in and the views are still loading.
  await page.addInitScript(() => {
    const desc = Object.getOwnPropertyDescriptor(MessagePort.prototype, "onmessage")!;
    Object.defineProperty(MessagePort.prototype, "onmessage", {
      ...desc,
      set(this: MessagePort, fn: ((e: MessageEvent) => void) | null) {
        desc.set!.call(this, fn && ((e: MessageEvent) => ((window as { __holdChanges?: boolean }).__holdChanges && e.data?.type === "change" ? undefined : fn(e))));
      },
    });
  });
  await openApp(page);
  const id = await addTask(page, "Deleted elsewhere");
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["Deleted elsewhere"]);
  await page.evaluate(() => ((window as { __holdChanges?: boolean }).__holdChanges = true));
  await exec(page, { DeleteTask: { id } });
  await row(c, "Deleted elsewhere").getByRole("button", { name: "Mark complete" }).click();
  await expect(page.getByTestId("snackbar")).toHaveText(/This task no longer exists\. It may have been deleted on another device\./);
  await expect(page.getByTestId("snackbar")).not.toContainText("not found");
});

test("a double click on Undo undoes one command", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Finish me");
  const c = card(page);
  await row(c, "Finish me").getByRole("button", { name: "Mark complete" }).click();
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).dblclick();
  await expect(rowTitles(c)).toHaveText(["Finish me"]);
  await expect(page.getByTestId("snackbar")).toBeHidden();
  await expect(rowTitles(c)).toHaveText(["Finish me"]); // adding it wasn't undone as well
});

test("a double click on a task's circle completes it once, and Undo works", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Finish me");
  const c = card(page);
  await settle(page);
  // Both before the page is drawn again.
  await row(c, "Finish me").getByRole("button", { name: "Mark complete" }).evaluate((b: HTMLElement) => (b.click(), b.click()));
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  await expect(rowTitles(c)).toHaveText(["Finish me"]);
  await expect(snack(page, "Couldn't undo")).toHaveCount(0);
  // It can be completed again.
  await row(c, "Finish me").getByRole("button", { name: "Mark complete" }).click();
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
});

test("a dialog's command sent before the last one answered takes its Undo button away", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Alpha");
  const c = card(page);
  await settle(page);
  await page.keyboard.press("c");
  await page.getByRole("dialog").getByPlaceholder("Add title").fill("Bravo");
  const save = await page.getByRole("dialog").getByRole("button", { name: "Save" }).elementHandle();
  // Not by role: an open dialog hides the rows from those.
  await page.locator("[data-testid=task-row] [aria-label='Mark complete']").evaluate((complete: HTMLElement, save) => {
    complete.click();
    (save as HTMLElement).click();
  }, save);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(rowTitles(c)).toHaveText(["Bravo"]);
  await expect(page.getByTestId("snackbar")).toBeHidden({ timeout: 2000 });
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

test("a new command takes the Undo button away", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Alpha");
  await addTask(page, "Bravo");
  const c = card(page);
  await row(c, "Alpha").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed")).toBeVisible();
  await row(c, "Bravo").getByRole("button", { name: "Star task" }).click();
  // Well before it would hide itself.
  await expect(page.getByTestId("snackbar")).toBeHidden({ timeout: 2000 });
  await expect(rowTitles(c)).toHaveText(["Bravo"]);
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
});

test("a command sent before the last one answered takes its Undo button away", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Alpha");
  await addTask(page, "Bravo");
  const c = card(page);
  const complete = await row(c, "Alpha").getByRole("button", { name: "Mark complete" }).elementHandle();
  await row(c, "Bravo").getByRole("button", { name: "Star task" }).evaluate((star, complete) => {
    (complete as HTMLElement).click();
    (star as HTMLElement).click();
  }, complete);
  await expect(c.getByRole("button", { name: "Completed (1)" })).toBeVisible();
  await expect(row(c, "Bravo").getByRole("button", { name: "Star task" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("snackbar")).toBeHidden({ timeout: 2000 });
  await expect(rowTitles(c)).toHaveText(["Bravo"]);
});

test("adding a task or renaming a list in a dialog takes the Undo button away", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await addTask(page, "Alpha");
  await addTask(page, "Bravo");
  const c = card(page);
  const snackbar = page.getByTestId("snackbar");
  await row(c, "Alpha").getByRole("button", { name: "Mark complete" }).click();
  await expect(snackbar).toBeVisible();
  await page.keyboard.press("c");
  await page.getByRole("dialog").getByPlaceholder("Add title").fill("Charlie");
  await page.getByRole("dialog").getByRole("button", { name: "Save" }).click();
  await expect(rowTitles(c)).toHaveText(["Charlie", "Bravo"]);
  await expect(snackbar).toBeHidden({ timeout: 1000 });
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await row(c, "Bravo").getByRole("button", { name: "Mark complete" }).click();
  await expect(snackbar).toBeVisible();
  await card(page, "Errands").getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitem", { name: "Rename list" }).click();
  await page.getByLabel("Enter name").fill("Chores");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(card(page, "Chores")).toBeVisible();
  await expect(snackbar).toBeHidden({ timeout: 1000 });
});

test("a new command leaves a plain message", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Alpha");
  await page.getByRole("button", { name: "Create new list" }).click();
  await page.getByLabel("Enter name").fill("Errands");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(snack(page, "List created")).toBeVisible();
  const star = row(card(page), "Alpha").getByRole("button", { name: "Star task" });
  await star.click();
  await expect(star).toHaveAttribute("aria-pressed", "true");
  await expect(snack(page, "List created")).toBeVisible();
});

test("Undo works after the change has synced", async ({ freshPage: page, cli }) => {
  await openApp(page);
  await addTask(page, "Finish me");
  const c = card(page);
  await cliJoin(page, cli);
  const onOtherDevice = async () => {
    await cli(["sync"]);
    const v = JSON.parse(await cli(["--json", "show"])) as ListView;
    return { open: v.open.map((n) => n.task.title), completed: v.completed.map((t) => t.title) };
  };
  await row(c, "Finish me").getByRole("button", { name: "Mark complete" }).click();
  const undo = snack(page, "Task completed").getByRole("button", { name: "Undo" });
  await undo.hover(); // the snackbar stays while the pointer is on it
  // The app syncs by itself.
  await expect.poll(onOtherDevice).toEqual({ open: [], completed: ["Finish me"] });
  await undo.click();
  await expect(rowTitles(c)).toHaveText(["Finish me"]);
  await expect(page.getByTestId("snackbar")).toBeHidden();
  await expect.poll(onOtherDevice).toEqual({ open: ["Finish me"], completed: [] });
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

test("completing a repeating task shows the next one at once and names its date", async ({ freshPage: page }) => {
  await openApp(page);
  const today = ymd(new Date());
  await addTask(page, "Water plants", { when: { AllDay: today }, repeat: daily });
  const c = card(page);
  await expect(row(c, "Water plants").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
  await row(c, "Water plants").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed. Next: Tomorrow")).toBeVisible();
  await expect(c.getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Tomorrow");
  await c.getByRole("button", { name: "Completed (1)" }).click();
  await expect(c.getByTestId("next-chip").getByTestId("chip-label")).toHaveText("Next: Tomorrow");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(rows(c)).toHaveCount(1);
  await expect(c.getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
});

test("a timed task turns red when its time passes, with no reload", async ({ freshPage: page }) => {
  await openApp(page);
  await page.evaluate(() => window.__velvet!.call({ op: "testTz", tz: "UTC" }));
  const noon = Date.UTC(2027, 5, 14, 12, 0);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), noon - 4000);
  await page.evaluate(() =>
    window.__velvet!.call({
      op: "exec",
      command: { AddTask: { list: "MyTasks", parent: null, title: "Call", details: "", when: { At: "2027-06-14T12:00:00Z" }, deadline: null, starred: false, repeat: null } },
    }),
  );
  const chip = row(card(page), "Call").getByTestId("date-chip");
  await expect(chip).toBeVisible();
  await expect(chip).not.toContainText("Overdue");
  await expect(chip).toContainText("Overdue", { timeout: 10_000 });
  // The same red as the "Past" heading.
  const red = await chip.evaluate((el) => getComputedStyle(el).color.match(/[\d.]+/g)!.map(Number));
  expect(red[0]).toBeGreaterThan(red[1]! + 80);
  expect(red[0]).toBeGreaterThan(red[2]! + 80);
});

test("a deadline is red once its day has passed", async ({ freshPage: page }) => {
  const day = (n: number) => {
    const d = new Date();
    return ymd(new Date(d.getFullYear(), d.getMonth(), d.getDate() + n));
  };
  await openApp(page);
  for (const [title, n] of [["Passed", -1], ["Current", 0]] as const) {
    await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: day(n), starred: false, repeat: null } });
  }
  const chip = (title: string) => row(card(page), title).getByTestId("deadline-chip");
  const color = (title: string) => chip(title).evaluate((e) => getComputedStyle(e).color);
  await expect(chip("Passed")).toContainText("Overdue:Due yesterday");
  await expect(chip("Current")).toContainText("Due today");
  await expect(chip("Current")).not.toContainText("Overdue");
  expect(await color("Passed")).not.toBe(await color("Current"));
});

test("a missed repeat moves on to its current occurrence", async ({ freshPage: page }) => {
  // On the real clock, which the core completes by.
  const day = (n: number) => {
    const d = new Date();
    return ymd(new Date(d.getFullYear(), d.getMonth(), d.getDate() + n));
  };
  await openApp(page);
  await addTask(page, "Daily", { when: { AllDay: day(-3) }, repeat: daily });
  await addTask(page, "Weekly", { when: { AllDay: day(-3) }, repeat: { ...daily, freq: "Weekly" } });
  const c = card(page);
  const chip = (title: string) => row(c, title).getByTestId("date-chip");
  const label = (title: string) => chip(title).getByTestId("chip-label");
  await expect(label("Daily")).toHaveText("Today");
  await expect(chip("Daily")).not.toContainText("Overdue");
  // Its next day hasn't come: the missed one stays, in red.
  await expect(chip("Weekly")).toContainText("Overdue");

  await row(c, "Daily").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed. Next: Tomorrow")).toBeVisible();
  await expect(label("Daily")).toHaveText("Tomorrow");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(label("Daily")).toHaveText("Today");

  // A day later, with the page open.
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  await page.clock.setFixedTime(tomorrow);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), tomorrow.getTime());
  await expect(label("Daily")).toHaveText("Today");
  await expect(chip("Daily")).not.toContainText("Overdue");
});

test("the next occurrence is due today after midnight", async ({ freshPage: page }) => {
  // The core stamps a completion with the real clock, and a repeat's next instance is the first one after that
  // (Taskwarrior's fixed+ rule), so the days here are the real today and tomorrow.
  const today = new Date();
  const at = (h: number, m: number, d = 0) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + d, h, m);
  // The worker has its own clock that page.clock cannot reach: shift it with the test hook.
  // Note: `testNow` re-runs the day check itself, so this exercises checkDay (the rollover logic),
  // not the midnight timer that triggers it in real use.
  const setNow = async (d: Date) => {
    await page.clock.setFixedTime(d);
    await page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: Date.now() }));
  };
  await page.clock.setFixedTime(at(23, 59));
  await openApp(page);
  await setNow(at(23, 59));
  await addTask(page, "Daily", { when: { AllDay: ymd(today) }, repeat: daily });
  const c = card(page);
  await expect(row(c, "Daily").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Today");
  await row(c, "Daily").getByRole("button", { name: "Mark complete" }).click();
  await expect(row(c, "Daily").getByTestId("date-chip").getByTestId("chip-label")).toHaveText("Tomorrow");
  await setNow(at(0, 1, 1));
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

test("completing a starred parent in Starred counts the open subtasks it doesn't show", async ({ freshPage: page }) => {
  await openApp(page);
  const parent = await addTask(page, "Errands", { starred: true });
  await addTask(page, "Post office", { parent });
  await addTask(page, "Bank", { parent });
  const done = await addTask(page, "Library", { parent });
  await exec(page, { Complete: { id: done } });
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  const s = card(page, "Starred");
  await expect(rowTitles(s)).toHaveText(["Errands"]);
  await row(s, "Errands").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "3 tasks completed")).toBeVisible();
});

test("a parent whose subtasks are all completed can't repeat, in its list or in Starred", async ({ freshPage: page }) => {
  await openApp(page);
  const parent = await addTask(page, "Errands", { starred: true });
  const done = await addTask(page, "Post office", { parent });
  await exec(page, { Complete: { id: done } });
  await addTask(page, "Lone errand", { starred: true });
  const c = card(page);
  await row(c, "Errands").getByTestId("task-title").click();
  await expect(c.getByRole("button", { name: "Repeat" })).toBeDisabled();
  await page.keyboard.press("Escape");

  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  const s = card(page, "Starred");
  await row(s, "Lone errand").getByTestId("task-title").click();
  await expect(s.getByRole("button", { name: "Repeat" })).toBeEnabled();
  await page.keyboard.press("Escape");
  await row(s, "Errands").getByTestId("task-title").click();
  await expect(s.getByRole("button", { name: "Repeat" })).toBeDisabled();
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
  // Esc leaves the next (empty) editor. Not a click on the title, which is the page's dropdown here.
  await page.keyboard.press("Escape");
  // (Order among tasks starred within the same second is not defined.)
  await expect(rowTitles(s)).toHaveCount(2);
  await expect(row(s, "Born starred")).toBeVisible();
  await expect(row(s, "Pin me")).toBeVisible();

  await row(s, "Pin me").getByRole("button", { name: "Star task" }).click();
  await expect(rowTitles(s)).toHaveText(["Born starred"]);
});

test("adding from Starred offers the lists, and keeps the chosen one for the next task", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await expect(card(page, "Errands")).toBeVisible(); // the new card moves the others, so a click could miss
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await expect(page.getByLabel("List", { exact: true })).toHaveCount(0); // a list's own card has no choice
  await page.keyboard.press("Escape");

  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  const s = card(page, "Starred");
  await s.getByRole("button", { name: "Add a starred task" }).click();
  const pick = s.getByLabel("List", { exact: true });
  await expect(pick).toHaveText("My Tasks");
  await page.keyboard.type("Mine");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Post parcel");
  await pick.click();
  await page.getByRole("option", { name: "Errands" }).click();
  // The focus is back in the title, so Enter saves.
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(pick).toHaveText("Errands");
  await page.keyboard.type("Buy stamps");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(rowTitles(s)).toHaveCount(3);
  const titles = (key: "MyTasks" | { Named: string }) =>
    page.evaluate((k) => window.__velvet!.call<{ open: { task: { title: string; starred: boolean } }[] }>({ op: "listView", key: k }).then((v) => v.open.map((n) => [n.task.title, n.task.starred])), key);
  expect(await titles("MyTasks")).toEqual([["Mine", true]]);
  expect(await titles({ Named: "Errands" })).toEqual([["Buy stamps", true], ["Post parcel", true]]);
});

test("links work in an opened task's title and details, and not in its row", async ({ freshPage: page }) => {
  await page.context().route("https://*.example/**", (route) => route.fulfill({ contentType: "text/html", body: "ok" }));
  await openApp(page);
  const long = "word ".repeat(30);
  await addTask(page, `Read https://a.example/x?y=1 ${long}`, { details: `${long}\n\nsee https://b.example/z. Then javascript:alert(1)` });
  const c = card(page);
  await expect(row(c, "Read").getByRole("link")).toHaveCount(0);
  await row(c, "Read").getByTestId("task-title").click();
  const editor = page.getByTestId("task-editor");
  const links = editor.getByRole("link");
  await expect(links).toHaveText(["https://a.example/x?y=1", "https://b.example/z"]);
  // The layer wraps its text exactly as the field does: same box, same height.
  for (const [i, name] of ["Title", "Details"].entries()) {
    const [field, layer] = await Promise.all([page.getByPlaceholder(name), editor.getByTestId("link-layer").nth(i)].map((l) => l.evaluate((el) => [el.getBoundingClientRect().x, el.getBoundingClientRect().width, el.scrollHeight])));
    expect(layer).toEqual(field);
  }
  for (const [link, url] of [[links.first(), "https://a.example/x?y=1"], [links.last(), "https://b.example/z"]] as const) {
    const [tab] = await Promise.all([page.context().waitForEvent("page"), link.click()]);
    expect(tab.url()).toBe(url);
    expect(await tab.evaluate(() => window.opener)).toBeNull();
    await tab.close();
  }
  // Opening one neither closed the editor nor took the focus from the title.
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  // Beside a link a click edits as before, and an edited link follows its text.
  await page.keyboard.press("ArrowLeft"); // the selected title: the cursor goes to its start
  await page.keyboard.type("Re");
  await page.getByPlaceholder("Details").click({ position: { x: 5, y: 5 } });
  await expect(page.getByPlaceholder("Details")).toBeFocused();
  await page.getByPlaceholder("Details").fill("now https://c.example");
  await expect(links).toHaveText(["https://a.example/x?y=1", "https://c.example"]);
  await page.keyboard.press("Escape");
  await expect(row(c, "ReRead")).toContainText("now https://c.example");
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
  await expect(page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: Number.NaN }))).rejects.toThrow(/finite/);
  await expect(page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: Number.POSITIVE_INFINITY }))).rejects.toThrow(/finite/);
  // A valid shift still works, and null restores the real clock.
  await page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: Date.now() }));
  await page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: null }));
});

test("Undo in the snackbar while an editor is open undoes the toast and keeps the editor", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Other");
  await addTask(page, "Finished");
  const c = card(page);
  await settle(page); // a row still sliding can leave the pointer between the press and the release
  await row(c, "Finished").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "Task completed")).toBeVisible();
  await rowTitles(c).filter({ hasText: "Other" }).click();
  await page.getByPlaceholder("Title").fill("Other, unsaved");
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  // The completion is undone; the editor was neither saved nor closed.
  await expect(rowTitles(c)).toHaveText(["Finished"]); // Other is in its editor, not a row
  // The real row, not the completed copy kept for a moment.
  await expect(row(c, "Finished").getByRole("button", { name: "Mark complete" })).toBeVisible();
  await expect(page.getByPlaceholder("Title")).toHaveValue("Other, unsaved");
  const view = await page.evaluate(() => window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" }));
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

test("a task with a deadline can't be given a repeat: the picker says why", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Due", details: "", when: { AllDay: ymd(new Date()) }, deadline: ymd(new Date()), starred: false, repeat: null } });
  const c = card(page);
  await rowTitles(c).first().click();
  // The editor's own Repeat button is off, with the reason as its tooltip.
  await expect(page.getByRole("button", { name: "Repeat", exact: true })).toBeDisabled();
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await expect(picker.getByRole("button", { name: "Repeat" })).toBeDisabled();
  await expect(picker.getByText("Remove the deadline to repeat this task.")).toBeVisible();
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
  const view = await page.evaluate(() => window.__velvet!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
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
  const view = await page.evaluate(() => window.__velvet!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
  expect(view.open[0].task.repeat).toBeNull();
});

test("Cancel in the repeat dialog changes nothing", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Water", { when: { AllDay: ymd(new Date()) } });
  const c = card(page);
  await rowTitles(c).first().click();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await c.getByTestId("card-title").click();
  const view = await page.evaluate(() => window.__velvet!.call<{ open: { task: { repeat: unknown } }[] }>({ op: "listView", key: "MyTasks" }));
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
  // Enter opens the next editor at once, while the first save may still be in flight.
  await page.keyboard.press("Enter");
  await page.keyboard.type("Quick two");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter"); // a second Enter on the empty editor adds nothing
  await page.keyboard.press("Escape");
  await expect(rowTitles(c)).toHaveText(["Quick two", "Quick one"]);
  await expect(rows(c)).toHaveCount(2);
});

/** Holds every AddTask the page sends until `release`, as a save waits behind a slow sync; `fail` answers the oldest with an error. */
async function holdSaves(page: Page) {
  await page.addInitScript(() => {
    type Held = { target: EventTarget; send(): void; id: number };
    const held: Held[] = [];
    let holding = false;
    for (const proto of [MessagePort.prototype, Worker.prototype] as { postMessage(m: unknown): void }[]) {
      const post = proto.postMessage;
      proto.postMessage = function (this: EventTarget, m: unknown) {
        const msg = m as { id: number; op?: string; command?: object } | undefined;
        if (holding && msg?.op === "exec" && "AddTask" in msg.command!) held.push({ target: this, id: msg.id, send: () => post.call(this, m) });
        else post.call(this, m);
      };
    }
    Object.assign(window, {
      __saves: {
        hold: () => void (holding = true),
        release: () => {
          holding = false;
          held.splice(0).forEach((h) => h.send());
        },
        fail: () => {
          const h = held.shift()!;
          h.target.dispatchEvent(new MessageEvent("message", { data: { id: h.id, ok: false, error: { kind: "storage", message: "Disk full" } } }));
        },
        count: () => held.length,
      },
    });
  });
  type Saves = { hold(): void; release(): void; fail(): void; count(): number };
  const call = (what: keyof Saves) => page.evaluate((w) => (window as unknown as { __saves: Saves }).__saves[w](), what);
  return { hold: () => call("hold"), release: () => call("release"), fail: () => call("fail"), count: () => call("count") };
}

test("typing goes on right after Enter while the saves wait", async ({ freshPage: page }) => {
  const saves = await holdSaves(page);
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await saves.hold();
  // No waits in between: every key must land, in the right task.
  for (const t of ["One", "Two", "Three"]) {
    await page.keyboard.type(t);
    await page.keyboard.press("Enter");
  }
  await page.keyboard.type("Fo");
  expect(await saves.count()).toBe(3);
  await expect(page.getByTestId("saving-task")).toHaveText(["Three", "Two", "One"]);
  await saves.release();
  await expect(rowTitles(c)).toHaveText(["Three", "Two", "One"]);
  await expect(page.getByTestId("saving-task")).toHaveCount(0);
  // The editor being typed in is untouched by the saves that finished.
  await page.keyboard.type("ur");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(rowTitles(c)).toHaveText(["Four", "Three", "Two", "One"]);
});

test("a save that fails after typing went on brings its text back", async ({ freshPage: page }) => {
  const saves = await holdSaves(page);
  await openApp(page);
  const c = card(page);
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.getByPlaceholder("Details").fill("Some notes");
  await page.getByPlaceholder("Title").click();
  await saves.hold();
  await page.keyboard.type("One");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Tw");
  await saves.fail();
  await expect(snack(page, "Disk full")).toBeVisible();
  const titles = page.getByPlaceholder("Title");
  await expect(titles).toHaveCount(2);
  await expect(titles.nth(1)).toHaveValue("One");
  await expect(page.getByPlaceholder("Details").nth(1)).toHaveValue("Some notes");
  // It doesn't take the focus from the task being typed.
  await page.keyboard.type("o");
  await expect(titles.nth(0)).toHaveValue("Two");
  await page.keyboard.press("Enter");
  await saves.release();
  await expect(rowTitles(c)).toHaveText(["Two"]);
  // Enter tries it again, and typing goes on in the empty editor that is already open.
  await titles.nth(1).click();
  await page.keyboard.press("Enter");
  await page.keyboard.type("Three");
  await expect(titles).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(rowTitles(c)).toHaveText(["Three", "One", "Two"]);
  await expect(row(c, "One")).toContainText("Some notes");
  await expect(titles).toHaveCount(0);
});

/**
 * Holds every board re-fetch the page sends until `release`, as a long list takes a while to read. `watch` notes, for
 * every frame from then on, how many times the card shows `title` (as a row, a task being saved or an open editor).
 */
async function holdViews(page: Page) {
  await page.addInitScript(() => {
    const held: (() => void)[] = [];
    let holding = false;
    let counts: number[] = [];
    for (const proto of [MessagePort.prototype, Worker.prototype] as { postMessage(m: unknown): void }[]) {
      const post = proto.postMessage;
      proto.postMessage = function (this: EventTarget, m: unknown) {
        if (holding && (m as { op?: string } | undefined)?.op === "allTasks") held.push(() => post.call(this, m));
        else post.call(this, m);
      };
    }
    Object.assign(window, {
      __views: {
        hold: () => void (holding = true),
        release: () => {
          holding = false;
          held.splice(0).forEach((send) => send());
        },
        watch: (title: string) => {
          const seen: number[] = (counts = []);
          const look = () => {
            if (seen !== counts) return;
            const card = document.querySelector("[data-testid=list-card]")!;
            const shown = [...card.querySelectorAll("[data-testid=task-title], [data-testid=saving-task]")].map((e) => e.textContent);
            const typed = [...card.querySelectorAll<HTMLTextAreaElement>("textarea[placeholder=Title]")].map((e) => e.value);
            seen.push([...shown, ...typed].filter((t) => t === title).length);
            requestAnimationFrame(look);
          };
          look();
        },
        seen: () => [...new Set(counts)],
      },
    });
  });
  type Views = { hold(): void; release(): void; watch(title: string): void; seen(): number[] };
  type W = { __views: Views };
  return {
    hold: () => page.evaluate(() => (window as unknown as W).__views.hold()),
    release: () => page.evaluate(() => (window as unknown as W).__views.release()),
    watch: (title: string) => page.evaluate((t) => (window as unknown as W).__views.watch(t), title),
    /** The different counts noted so far. */
    seen: () => page.evaluate(() => (window as unknown as W).__views.seen()),
  };
}

/** Waits until the core has an open task called `title`, then for the page to have dealt with the save's answer. */
async function saved(page: Page, title: string) {
  await expect
    .poll(() => page.evaluate(() => window.__velvet!.call<ListView>({ op: "listView", key: "MyTasks" }).then((v) => v.open.flatMap((n) => [n.task.title, ...n.subtasks.map((x) => x.title)]))))
    .toContain(title);
  await page.waitForTimeout(200);
}

for (const [how, key] of [
  ["and typing goes on", "Enter"],
  ["and the editor closes", "Escape"],
  ["and a subtask is next", "Control+Alt+Enter"],
] as const) {
  test(`an added task stays in view until its row is there, ${how}`, async ({ freshPage: page }) => {
    const views = await holdViews(page);
    await openApp(page);
    const c = card(page);
    await c.getByRole("button", { name: "Add a task" }).click();
    await views.hold();
    await page.keyboard.type("One");
    await views.watch("One");
    await page.keyboard.press(key);
    await saved(page, "One");
    await views.release();
    await expect(rowTitles(c)).toHaveText(["One"]);
    await page.waitForTimeout(200);
    expect(await views.seen()).toEqual([1]);
  });
}

test("an edited task never shows its old title again", async ({ freshPage: page }) => {
  const views = await holdViews(page);
  await openApp(page);
  const c = card(page);
  await addTask(page, "Old");
  await rowTitles(c).click();
  await page.getByPlaceholder("Title").fill("New");
  await views.hold();
  await views.watch("New");
  await page.keyboard.press("Enter");
  await saved(page, "New");
  await views.release();
  await expect(rowTitles(c)).toHaveText(["New"]);
  await page.waitForTimeout(200);
  expect(await views.seen()).toEqual([1]);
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

test("date sort groups tasks under headings", async ({ freshPage: page }) => {
  await openApp(page);
  const today = new Date();
  const inDays = (n: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + n);
  const label = new Intl.DateTimeFormat("en-US", { weekday: "short", month: "short", day: "numeric", ...(inDays(3).getFullYear() === today.getFullYear() ? {} : { year: "numeric" }) }).format(inDays(3));
  await addTask(page, "Old", { when: { AllDay: ymd(inDays(-1)) } });
  await addTask(page, "Now", { when: { AllDay: ymd(today) } });
  await addTask(page, "Next", { when: { AllDay: ymd(inDays(1)) } });
  await addTask(page, "Later", { when: { AllDay: ymd(inDays(3)) } });
  await addTask(page, "Undated");
  const c = card(page);
  const headings = c.getByTestId("date-heading");
  const sortBy = async (name: string) => {
    await c.getByRole("button", { name: "List options" }).click();
    await page.getByRole("menu").getByRole("menuitemradio", { name }).click();
  };
  await expect(headings).toHaveCount(0);
  await sortBy("Date");
  await expect(headings).toHaveText(["Past", "Today", "Tomorrow", label, "No date"]);
  await sortBy("Deadline");
  await expect(headings).toHaveText(["No deadline"]);
  await sortBy("My order");
  await expect(headings).toHaveCount(0);
});

test("headings follow the day change", async ({ freshPage: page }) => {
  const today = new Date();
  const at = (h: number, m: number, d = 0) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + d, h, m);
  const setNow = async (d: Date) => {
    await page.clock.setFixedTime(d);
    await page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: Date.now() }));
  };
  await page.clock.setFixedTime(at(23, 59));
  await openApp(page);
  await setNow(at(23, 59));
  await addTask(page, "Dated", { when: { AllDay: ymd(at(0, 0, 1)) } });
  const c = card(page);
  await c.getByRole("button", { name: "List options" }).click();
  await page.getByRole("menu").getByRole("menuitemradio", { name: "Date" }).click();
  await expect(c.getByTestId("date-heading")).toHaveText(["Tomorrow"]);
  await setNow(at(0, 1, 1));
  await expect(c.getByTestId("date-heading")).toHaveText(["Today"]);
});

test("Keep reminding: set in the picker, a bell on the row, and gone with the date", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Pills", { when: { AllDay: ymd(new Date()) } });
  const nag = () => page.evaluate(() => window.__velvet!.call<{ open: { task: { nag: number | null } }[] }>({ op: "listView", key: "MyTasks" })).then((v) => v.open[0].task.nag);
  const bell = page.getByTestId("date-chip").getByText("notifications", { exact: true });
  await expect(bell).toHaveCount(0);
  await page.getByText("Pills").click();
  await page.getByRole("button", { name: "Set date and time" }).click();
  const picker = page.getByTestId("datetime-picker");
  await picker.getByRole("combobox", { name: "Keep reminding" }).click();
  await page.getByRole("option", { name: "Every 30 min" }).click();
  await expect(picker.getByText("Repeats on Android")).toBeVisible();
  await picker.getByRole("button", { name: "Done" }).click();
  await expect(picker).toBeHidden();
  await page.keyboard.press("Enter");
  await expect.poll(nag).toBe(30);
  await expect(bell).toHaveCount(1);
  await page.getByText("Pills").click();
  await page.getByRole("button", { name: "Clear date" }).click();
  await page.getByPlaceholder("Title").press("Enter");
  await expect.poll(nag).toBeNull();
});
