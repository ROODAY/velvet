import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListView } from "../src/core/generated/ListView";
import { cliJoin, expect, holdMoves, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

async function addTask(page: Page, title: string, extra: { parent?: string; list?: "MyTasks" | { Named: string } } = {}): Promise<string> {
  const out = await exec(page, {
    AddTask: { list: extra.list ?? "MyTasks", parent: extra.parent ?? null, title, details: "", when: null, deadline: null, starred: false, repeat: null },
  });
  return (out as { Task: string }).Task;
}

/**
 * Adds tasks so they display in the given order, and waits until the card shows them all. Without that wait a test can
 * focus a row while later rows have yet to appear above it (so a key press finds no neighbour).
 */
async function seed(page: Page, titles: string[]) {
  for (const t of [...titles].reverse()) await addTask(page, t);
  const seeded = card(page).getByTestId("task-title").filter({ hasText: new RegExp(`^(${titles.join("|")})$`) });
  await expect(seeded).toHaveText(titles);
}

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
const row = (scope: Locator, title: string) => rows(scope).filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const header = (scope: Locator) => scope.locator("[data-card-header]");
const snack = (page: Page, text: string | RegExp) => page.getByTestId("snackbar").filter({ hasText: text });
const view = (page: Page, key: "MyTasks" | { Named: string } = "MyTasks") => page.evaluate((k) => window.__velvet!.call<ListView>({ op: "listView", key: k }), key);
const order = async (page: Page) => (await view(page)).open.map((n) => n.task.title);

test("up, down, home and end move task focus", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  const c = card(page);
  await row(c, "Two").focus();
  await page.keyboard.press("ArrowUp");
  await expect(row(c, "One")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(row(c, "One")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(row(c, "Two")).toBeFocused();
  await page.keyboard.press("End");
  await expect(row(c, "Three")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(row(c, "Three")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(row(c, "One")).toBeFocused();
});

test("focus is a roving tab stop", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  const c = card(page);
  await row(c, "Two").focus();
  await expect(row(c, "Two")).toHaveAttribute("tabindex", "0");
  await expect(row(c, "One")).toHaveAttribute("tabindex", "-1");
  await expect(row(c, "Three")).toHaveAttribute("tabindex", "-1");
});

test("c opens the create dialog", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  await row(card(page), "One").focus();
  await page.keyboard.press("c");
  await expect(page.getByRole("dialog").getByPlaceholder("Add title")).toBeFocused();
  await page.keyboard.type("cc"); // typing in the dialog does not re-trigger shortcuts
  await expect(page.getByRole("dialog").getByPlaceholder("Add title")).toHaveValue("cc");
});

test("space completes, with the same snackbar", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  const c = card(page);
  await row(c, "One").focus();
  await page.keyboard.press("Space");
  await expect(rowTitles(c)).toHaveText(["Two"]);
  await expect(snack(page, "Task completed")).toBeVisible();
  await expect(row(c, "Two")).toBeFocused();
});

test("enter and return edit the task", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  const c = card(page);
  await row(c, "One").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByPlaceholder("Title")).toHaveValue("One");
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await row(c, "One").focus();
  await page.keyboard.press("NumpadEnter");
  await expect(page.getByPlaceholder("Title")).toHaveValue("One");
});

for (const key of ["Backspace", "Delete"]) {
  test(`${key} deletes with undo`, async ({ freshPage: page }) => {
    await openApp(page);
    await seed(page, ["One", "Two"]);
    const c = card(page);
    await row(c, "One").focus();
    await page.keyboard.press(key);
    await expect(rowTitles(c)).toHaveText(["Two"]);
    await expect(snack(page, "Task deleted")).toBeVisible();
    await snack(page, "Task deleted").getByRole("button", { name: "Undo" }).click();
    await expect(rowTitles(c)).toHaveText(["One", "Two"]);
  });
}

test("undo says so when the task has changed on another device since", async ({ freshPage: page, cli }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  const sync = () => page.evaluate(() => window.__velvet!.call({ op: "sync" }));
  const c = card(page);
  await row(c, "One").focus();
  await page.keyboard.press("Space");
  const undo = snack(page, "Task completed").getByRole("button", { name: "Undo" });
  await undo.hover(); // the snackbar stays while the pointer is on it
  await sync();
  await cliJoin(page, cli);
  const { completed } = JSON.parse(await cli(["--json", "show"])) as ListView;
  expect(completed.map((t) => t.title)).toEqual(["One"]);
  await cli(["rm", completed[0]!.id]);
  await cli(["sync"]);
  await sync();
  await undo.click();
  await expect(snack(page, "Couldn't undo")).toBeVisible();
  await expect(rowTitles(c)).toHaveText(["Two"]);
});

test("ctrl+up and ctrl+down move a task", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  const c = card(page);
  await row(c, "Two").focus();
  await page.keyboard.press("Control+ArrowUp");
  await expect(rowTitles(c)).toHaveText(["Two", "One", "Three"]);
  await expect(row(c, "Two")).toBeFocused();
  await page.keyboard.press("Control+ArrowDown");
  await expect(rowTitles(c)).toHaveText(["One", "Two", "Three"]);
  await page.keyboard.press("Control+ArrowDown");
  await expect(rowTitles(c)).toHaveText(["One", "Three", "Two"]);
  await expect(row(c, "Two")).toBeFocused();
  await expect.poll(() => order(page)).toEqual(["One", "Three", "Two"]);
});

test("keyboard moves do nothing outside My order", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  await exec(page, { SetListSort: { list: "MyTasks", sort: "Title" } });
  const c = card(page);
  // Wait for the card to show the new sort: keys pressed before it does would still move rows.
  await expect(rowTitles(c)).toHaveText(["One", "Three", "Two"]);
  await row(c, "Two").focus();
  await page.keyboard.press("Control+ArrowUp");
  await page.keyboard.press("Control+Shift+ArrowDown");
  await page.keyboard.press("Control+]");
  await expect(row(c, "Two")).toHaveAttribute("data-depth", "0");
  await exec(page, { SetListSort: { list: "MyTasks", sort: "MyOrder" } });
  await expect(rowTitles(c)).toHaveText(["One", "Two", "Three"]);
  expect(await order(page)).toEqual(["One", "Two", "Three"]);
});

test("ctrl+shift+up and ctrl+shift+down move a task to the top and bottom", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  const c = card(page);
  await row(c, "Two").focus();
  await page.keyboard.press("Control+Shift+ArrowUp");
  await expect(rowTitles(c)).toHaveText(["Two", "One", "Three"]);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(rowTitles(c)).toHaveText(["One", "Three", "Two"]);
  await expect(row(c, "Two")).toBeFocused();
});

test("ctrl+] indents and ctrl+[ unindents", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["Parent", "Child"]);
  const c = card(page);
  await row(c, "Child").focus();
  await page.keyboard.press("Control+]");
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "1");
  await expect(row(c, "Child")).toBeFocused();
  await page.keyboard.press("Control+[");
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "0");
  await expect(row(c, "Child")).toBeFocused();
  // Tab is not indent.
  await page.keyboard.press("Tab");
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "0");
});

test("an invalid indent shows the core's message", async ({ freshPage: page }) => {
  await openApp(page);
  const p = await addTask(page, "Parent");
  await addTask(page, "Child", { parent: p });
  await seed(page, ["Top"]);
  const c = card(page);
  // Top is first now; Parent has a subtask, so it cannot become a subtask of Top.
  await row(c, "Parent").focus();
  await page.keyboard.press("Control+]");
  await expect(snack(page, /subtasks can't become a subtask/)).toBeVisible();
});

test("s toggles the star, + and = add it, - removes it", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  const c = card(page);
  const star = row(c, "One").getByRole("button", { name: "Star task" });
  await row(c, "One").focus();
  await page.keyboard.press("s");
  await expect(star).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("s");
  await expect(star).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("+");
  await expect(star).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("-");
  await expect(star).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("=");
  await expect(star).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("+");
  await expect(star).toHaveAttribute("aria-pressed", "true");
});

test("left focuses the list header and right returns to the first task", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  const c = card(page);
  await row(c, "Two").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(header(c)).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(row(c, "One")).toBeFocused();
});

for (const key of [".", "v"]) {
  test(`${key === "." ? "period" : key} opens the task menu`, async ({ freshPage: page }) => {
    await openApp(page);
    await seed(page, ["One"]);
    await row(card(page), "One").focus();
    await page.keyboard.press(key);
    await expect(page.getByRole("menu").getByRole("menuitem", { name: "Add deadline" })).toBeVisible();
  });
}

test("escape and shift+enter exit edit mode, enter adds, ctrl+alt+enter adds a subtask", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  const c = card(page);
  await row(c, "One").click();
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  // Escape saves what was typed, like Shift+Enter.
  await row(c, "One").click();
  await page.keyboard.press("End");
  await page.keyboard.type("?");
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(rowTitles(c)).toHaveText(["One?"]);
  // Shift+Enter saves and exits.
  await row(c, "One\\?").click();
  await page.keyboard.press("End"); // the editor opens with the title selected
  await page.keyboard.type("!");
  await page.keyboard.press("Shift+Enter");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(rowTitles(c)).toHaveText(["One?!"]);
  // Enter while adding saves and opens another editor.
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("Two");
  await page.keyboard.press("Enter");
  await expect(page.getByPlaceholder("Title")).toHaveValue("");
  // Ctrl+Alt+Enter saves and opens a subtask editor under the new task.
  await page.keyboard.type("Three");
  await page.keyboard.press("Control+Alt+Enter");
  await expect(rowTitles(c)).toHaveText(["Three", "Two", "One?!"]);
  await expect(page.getByPlaceholder("Title")).toHaveValue("");
  await expect(page.getByPlaceholder("Title")).toBeFocused();
  await page.keyboard.type("Sub");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape"); // the new empty draft is discarded
  await expect(row(c, "Sub")).toHaveAttribute("data-depth", "1");
  const v = await view(page);
  expect(v.open[0].task.title).toBe("Three");
  expect(v.open[0].subtasks.map((s) => s.title)).toEqual(["Sub"]);
});

test("leaving the editor with the keyboard gives the focus back", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["Three", "Two", "One"]);
  const c = card(page);
  const closed = () => expect(page.getByPlaceholder("Title")).toHaveCount(0);
  // Unchanged, then changed.
  await row(c, "Two").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await closed();
  await expect(row(c, "Two")).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.type("!");
  await page.keyboard.press("Escape");
  await closed();
  await expect(row(c, "Two!")).toBeFocused();
  // An empty draft has no row: back to the last one.
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.press("Escape");
  await closed();
  await expect(row(c, "Two!")).toBeFocused();
  // A new task's own row.
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("New");
  await page.keyboard.press("Escape");
  await closed();
  await expect(row(c, "New")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(row(c, "New")).not.toBeFocused();
  // A click elsewhere closes it too, and keeps the focus where it went.
  await row(c, "New").click();
  await page.mouse.click(5, page.viewportSize()!.height - 5);
  await closed();
  await expect(page.locator("[data-focus-row]:focus")).toHaveCount(0);
});

test("leaving the editor gives the focus back in Starred too", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  await row(card(page), "One").focus();
  await page.keyboard.press("s");
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "Starred" }).click();
  const starred = page.getByTestId("list-card").first();
  await row(starred, "One").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Title")).toHaveCount(0);
  await expect(row(starred, "One")).toBeFocused();
});

test("task shortcuts are ignored while a text field has focus", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  const c = card(page);
  await row(c, "One").click();
  await page.keyboard.press("End");
  await page.keyboard.type("c l s v . =");
  await expect(page.getByPlaceholder("Title")).toHaveValue("One" + "c l s v . =");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("menu")).toHaveCount(0);
});

test("ctrl+up and ctrl+down move a list, ctrl+shift to top and bottom", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { CreateList: { name: "Reading" } });
  const titles = page.getByTestId("card-title");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  await header(card(page, "Errands")).focus();
  await page.keyboard.press("Control+ArrowDown");
  await expect(titles).toHaveText(["My Tasks", "Reading", "Errands"]);
  await expect(header(card(page, "Errands"))).toBeFocused();
  await page.keyboard.press("Control+ArrowUp");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  await page.keyboard.press("Control+Shift+ArrowUp");
  await expect(titles).toHaveText(["Errands", "My Tasks", "Reading"]);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(titles).toHaveText(["My Tasks", "Reading", "Errands"]);
  await expect(header(card(page, "Errands"))).toBeFocused();
  // The sidebar follows.
  await expect(page.getByRole("navigation", { name: "Sidebar" }).getByRole("listitem")).toHaveText([/My Tasks/, /Reading/, /Errands/]);
});

test("list moves made while the core is busy build on each other", async ({ freshPage: page }) => {
  const moves = await holdMoves(page);
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { CreateList: { name: "Reading" } });
  const titles = page.getByTestId("card-title");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  await header(card(page, "Errands")).focus();
  await moves.hold();
  await page.keyboard.press("Control+ArrowDown");
  await expect(titles).toHaveText(["My Tasks", "Reading", "Errands"]);
  await expect(header(card(page, "Errands"))).toBeFocused();
  await page.keyboard.press("Control+ArrowUp");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  await page.keyboard.press("Control+ArrowUp");
  await expect(titles).toHaveText(["Errands", "My Tasks", "Reading"]);
  await moves.release();
  await expect(page.getByRole("navigation", { name: "Sidebar" }).getByRole("listitem")).toHaveText([/Errands/, /My Tasks/, /Reading/]);
  await expect(titles).toHaveText(["Errands", "My Tasks", "Reading"]);
});

test("ctrl+p prints the focused list", async ({ freshPage: page }) => {
  await openApp(page);
  await page.evaluate(() => {
    (window as unknown as { printed: number }).printed = 0;
    window.print = () => {
      (window as unknown as { printed: number }).printed++;
    };
  });
  await header(card(page)).focus();
  await page.keyboard.press("Control+p");
  expect(await page.evaluate(() => (window as unknown as { printed: number }).printed)).toBe(1);
});

test("l opens the new list dialog", async ({ freshPage: page }) => {
  await openApp(page);
  await header(card(page)).focus();
  await page.keyboard.press("l");
  await expect(page.getByRole("dialog", { name: "Create new list" })).toBeVisible();
});

test("enter on the list header adds a task", async ({ freshPage: page }) => {
  await openApp(page);
  await header(card(page)).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByPlaceholder("Title")).toBeFocused();
});

test("left on the list header focuses the sidebar", async ({ freshPage: page }) => {
  await openApp(page);
  await header(card(page)).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "All tasks" })).toBeFocused();
});

for (const key of [".", "v"]) {
  test(`${key === "." ? "period" : key} opens the list menu`, async ({ freshPage: page }) => {
    await openApp(page);
    await header(card(page)).focus();
    await page.keyboard.press(key);
    await expect(page.getByRole("menu").getByRole("menuitem", { name: "Rename list" })).toBeVisible();
  });
}

test("ctrl+z undoes", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  const c = card(page);
  await row(c, "One").focus();
  await page.keyboard.press("Delete");
  await expect(rowTitles(c)).toHaveText(["Two"]);
  await page.keyboard.press("Control+z");
  await expect(rowTitles(c)).toHaveText(["One", "Two"]);
});

test("Ctrl+Z says Undone", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  await row(card(page), "One").focus();
  await page.keyboard.press("Delete");
  await expect(snack(page, "Task deleted")).toBeVisible();
  await page.keyboard.press("Control+z");
  await expect(page.getByTestId("snackbar")).toHaveText("Undone"); // and no Undo button
});

test("Ctrl+Z twice goes back across a sync", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two", "Three"]);
  const c = card(page);
  await row(c, "One").focus();
  await page.keyboard.press("Delete");
  await expect(rowTitles(c)).toHaveText(["Two", "Three"]);
  await page.evaluate(() => window.__velvet!.call({ op: "sync" }));
  await expect(row(c, "Two")).toBeFocused();
  await page.keyboard.press("Delete");
  await expect(rowTitles(c)).toHaveText(["Three"]);
  await page.keyboard.press("Control+z");
  await expect(rowTitles(c)).toHaveText(["Two", "Three"]);
  await page.keyboard.press("Control+z");
  await expect(rowTitles(c)).toHaveText(["One", "Two", "Three"]);
});

test("ctrl+/ opens the shortcuts dialog and the help menu does too", async ({ freshPage: page }) => {
  await openApp(page);
  await page.keyboard.press("Control+/");
  const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(dialog).toBeVisible();
  for (const section of ["Navigation", "Task actions", "Editing tasks", "List actions", "Application"]) await expect(dialog.getByText(section, { exact: true })).toBeVisible();
  await expect(dialog.getByText("Report spam")).toHaveCount(0);
  await expect(dialog.getByText("Ctrl+]", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toHaveCount(0);
  await page.getByRole("button", { name: "Support" }).click();
  await page.getByRole("menuitem", { name: "Keyboard shortcuts" }).click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("ctrl+alt+, jumps to the main panel", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One", "Two"]);
  await expect(rows(card(page))).toHaveCount(2);
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name: "All tasks" }).focus();
  await page.keyboard.press("Control+Alt+,");
  await expect(row(card(page), "One")).toBeFocused();
});

test("task shortcuts are ignored in the notes and the date field too", async ({ freshPage: page }) => {
  await openApp(page);
  await seed(page, ["One"]);
  const c = card(page);
  await row(c, "One").click();
  const notes = page.getByPlaceholder("Details");
  await notes.click();
  await page.keyboard.type("c l s v . =");
  await expect(notes).toHaveValue("c l s v . =");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("menu")).toHaveCount(0);
  // The picker's time field.
  await page.getByRole("button", { name: "Set date and time" }).click();
  const time = page.getByTestId("datetime-picker").getByRole("combobox", { name: "Set time" });
  await time.click();
  await page.keyboard.type("c l s");
  await expect(time).toHaveValue(/c l s/);
  await expect(page.getByRole("dialog", { name: /Create/ })).toHaveCount(0);
  await expect(page.getByTestId("datetime-picker")).toBeVisible();
});
