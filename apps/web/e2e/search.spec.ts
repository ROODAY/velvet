// Search: opening and closing it (button, Ctrl+F, Esc, the X, Back), its address, filters and live results.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListKey } from "../src/core/generated/ListKey";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

async function addTask(page: Page, title: string, extra: { list?: ListKey; parent?: string; details?: string } = {}): Promise<string> {
  const out = await exec(page, {
    AddTask: { list: extra.list ?? "MyTasks", parent: extra.parent ?? null, title, details: extra.details ?? "", when: null, deadline: null, starred: false, repeat: null },
  });
  return (out as { Task: string }).Task;
}

async function addList(page: Page, name: string): Promise<ListKey> {
  return ((await exec(page, { CreateList: { name } })) as { List: ListKey }).List;
}

const field = (page: Page) => page.getByRole("textbox", { name: "Search tasks" });
const results = (page: Page) => page.getByRole("region", { name: "Search results" });
const titles = (scope: Locator) => scope.getByTestId("task-title");
const row = (scope: Locator, title: string) => scope.getByTestId("task-row").filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const snack = (page: Page, text: string) => page.getByTestId("snackbar").filter({ hasText: text });

test("search opens with its button and Ctrl+F, and Esc, the X and Back return to the page it was opened from", async ({ freshPage: page }) => {
  await openApp(page);
  const sidebar = page.getByRole("navigation", { name: "Sidebar" });

  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(page).toHaveURL(/\/search\?test=1&q=$/);
  await expect(field(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(field(page)).toHaveCount(0);

  // Ctrl+F from the Starred page; the X goes back there.
  await sidebar.getByRole("link", { name: "Starred" }).click();
  await page.keyboard.press("Control+f");
  await expect(field(page)).toBeFocused();
  await page.getByRole("button", { name: "Close search" }).click();
  await expect(page).toHaveURL(/\/starred\?test=1$/);

  // Back closes it too.
  await page.keyboard.press("Control+f");
  await field(page).fill("milk");
  await expect(page).toHaveURL(/q=milk/);
  await page.goBack();
  await expect(page).toHaveURL(/\/starred\?test=1$/);
  await expect(field(page)).toHaveCount(0);
});

test("a second Ctrl+F in the search field is left to the browser", async ({ freshPage: page }) => {
  await openApp(page);
  // Records whether the page kept Ctrl+F from the browser (the listener on window runs after the app's on document).
  await page.evaluate(() => {
    const w = window as unknown as { __ctrlF: boolean[] };
    w.__ctrlF = [];
    window.addEventListener("keydown", (e) => {
      if (e.ctrlKey && e.key.toLowerCase() === "f") w.__ctrlF.push(e.defaultPrevented);
    });
  });
  await page.keyboard.press("Control+f");
  await expect(field(page)).toBeFocused();
  await page.keyboard.press("Control+f");
  expect(await page.evaluate(() => (window as unknown as { __ctrlF: boolean[] }).__ctrlF)).toEqual([true, false]);
});

test("on a Mac only Cmd+F opens search: Ctrl+F is left to the text field; elsewhere only Ctrl+F", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Buy milk");
  const card = page.getByTestId("list-card").first();
  // Not a Mac: Cmd (Meta) does nothing.
  await page.locator("body").press("Meta+f");
  await expect(field(page)).toHaveCount(0);

  await page.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" });
    Object.defineProperty(Navigator.prototype, "userAgentData", { get: () => ({ platform: "macOS" }) });
  });
  await page.reload();
  await row(card, "Buy milk").getByTestId("task-title").click();
  const title = card.getByPlaceholder("Title");
  await expect(title).toBeFocused();
  await page.keyboard.press("Control+f");
  await expect(title).toBeFocused();
  await expect(field(page)).toHaveCount(0);
  await page.keyboard.press("Meta+f");
  await expect(field(page)).toBeFocused();
  await page.getByRole("button", { name: "Close search" }).click();
  await expect(page.getByRole("button", { name: "Search", exact: true })).toHaveAttribute("title", "Search (Cmd+F)");
  await page.keyboard.press("Control+/");
  await expect(page.getByRole("dialog").getByText("Cmd+F")).toBeVisible();
});

test("Ctrl+F in a task's editor saves what was typed, then opens search", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Buy milk");
  const card = page.getByTestId("list-card").first();
  await row(card, "Buy milk").getByTestId("task-title").click();
  await expect(card.getByPlaceholder("Title")).toBeFocused();
  await card.getByPlaceholder("Title").fill("Buy oat milk");
  await page.keyboard.press("Control+f");
  await expect(field(page)).toBeFocused();
  await field(page).fill("milk");
  await expect(titles(results(page))).toHaveText(["Buy oat milk"]);

  // A new task's editor too.
  await page.getByRole("button", { name: "Close search" }).click();
  await page.getByTestId("list-card").first().getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("Fresh bread");
  await page.keyboard.press("Control+f");
  await expect(field(page)).toBeFocused();
  await field(page).fill("bread");
  await expect(titles(results(page))).toHaveText(["Fresh bread"]);
});

test("results follow typing, grouped by list, with a subtask's parent; the address keeps them through a reload", async ({ freshPage: page }) => {
  await openApp(page);
  const home = await addList(page, "Home");
  await addTask(page, "Dentist: repeat X-ray");
  const parent = await addTask(page, "Errands", { list: home });
  await addTask(page, "Call the dentist", { list: home, parent });
  await addTask(page, "Café visit", { list: home });

  await page.keyboard.press("Control+f");
  await field(page).pressSequentially("rep dent");
  await expect(titles(results(page))).toHaveText(["Dentist: repeat X-ray"]);
  await field(page).fill("dent");
  await expect(page.getByTestId("group-heading")).toHaveText(["My Tasks1", "Home1"]);
  await expect(titles(results(page))).toHaveText(["Dentist: repeat X-ray", "Call the dentist"]);
  await expect(row(results(page), "Call the dentist").getByTestId("task-context")).toHaveText("Errands");
  // Accents are ignored.
  await field(page).fill("cafe");
  await expect(titles(results(page))).toHaveText(["Café visit"]);
  await expect(page).toHaveURL(/q=cafe/);

  await page.reload();
  await expect(field(page)).toHaveValue("cafe");
  await expect(titles(results(page))).toHaveText(["Café visit"]);
  // Opened by its address, closing goes to the board.
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/\/\?test=1$/);

  // An empty box shows nothing.
  await page.keyboard.press("Control+f");
  await expect(results(page)).toHaveCount(0);
  await field(page).fill("   ");
  await page.waitForTimeout(300);
  await expect(results(page)).toHaveCount(0);
});

test("filters: status, details and lists, and the hints when nothing matches", async ({ freshPage: page }) => {
  await openApp(page);
  const home = await addList(page, "Home");
  const done = await addTask(page, "Paint the fence");
  await exec(page, { Complete: { id: done } });
  await addTask(page, "Garden", { details: "paint the shed" });
  await addTask(page, "Paint the door", { list: home });

  await page.keyboard.press("Control+f");
  await field(page).fill("fence");
  const none = page.getByTestId("no-results");
  await expect(none).toContainText("No tasks match");
  await none.getByRole("button", { name: "Search completed tasks too" }).click();
  await expect(page).toHaveURL(/status=both/);
  await expect(page.getByRole("button", { name: "Status: Open and completed" })).toBeVisible();
  await expect(titles(results(page))).toHaveText(["Paint the fence"]);
  await expect(row(results(page), "Paint the fence").getByRole("button", { name: "Mark incomplete" })).toBeVisible();

  await field(page).fill("shed");
  await expect(none.getByRole("button", { name: "Search details too" })).toBeVisible();
  await page.getByRole("button", { name: "Search in: Title" }).click();
  await page.getByRole("menuitemradio", { name: "Title and details" }).click();
  await expect(titles(results(page))).toHaveText(["Garden"]);
  await expect(page).toHaveURL(/in=details/);

  await field(page).fill("paint");
  await expect(titles(results(page))).toHaveText(["Garden", "Paint the fence", "Paint the door"]);
  await page.getByRole("button", { name: "Lists: All lists" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Home" }).click();
  await page.keyboard.press("Escape");
  await expect(titles(results(page))).toHaveText(["Paint the door"]);
  await expect(page).toHaveURL(/list=Home/);
  await expect(page.getByRole("button", { name: "Lists: Home" })).toBeVisible();

  // Filters reset when search closes.
  await page.getByRole("button", { name: "Close search" }).click();
  await page.keyboard.press("Control+f");
  await expect(page.getByRole("button", { name: "Status: Open" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Search in: Title" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Lists: All lists" })).toBeVisible();
});

test("a result is completed, undone, starred and edited as in a list", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Buy milk");
  await addTask(page, "Buy bread");
  await page.keyboard.press("Control+f");
  await field(page).fill("buy");
  await expect(titles(results(page))).toHaveText(["Buy bread", "Buy milk"]);

  await row(results(page), "Buy milk").getByRole("button", { name: "Mark complete" }).click();
  await expect(titles(results(page))).toHaveText(["Buy bread"]);
  await snack(page, "Task completed").getByRole("button", { name: "Undo" }).click();
  await expect(titles(results(page))).toHaveText(["Buy bread", "Buy milk"]);

  await row(results(page), "Buy milk").getByRole("button", { name: "Star task" }).click();
  await expect(row(results(page), "Buy milk").getByRole("button", { name: "Star task" })).toHaveAttribute("aria-pressed", "true");

  await row(results(page), "Buy bread").getByTestId("task-title").click();
  const title = results(page).getByPlaceholder("Title");
  await expect(title).toBeFocused();
  await title.fill("Buy rye bread");
  await page.keyboard.press("Escape");
  await expect(titles(results(page))).toHaveText(["Buy rye bread", "Buy milk"]);
  // Esc in the editor saved it; search is still open.
  await expect(field(page)).toBeVisible();
});

test("Esc with focus tabbed out of a result's editor saves and closes the editor first; the next Esc closes search", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Buy milk");
  await addTask(page, "Buy bread");
  await page.keyboard.press("Control+f");
  await field(page).fill("buy");
  await row(results(page), "Buy milk").getByTestId("task-title").click();
  const title = results(page).getByPlaceholder("Title");
  await title.fill("Buy oat milk");
  // Out of the editor with the keyboard (not a click, which saves).
  await page.keyboard.press("Shift+Tab");
  expect(await page.evaluate(() => !!document.activeElement?.closest("[data-testid=task-editor]"))).toBe(false);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("task-editor")).toHaveCount(0);
  await expect(field(page)).toBeVisible();
  await expect(titles(results(page))).toHaveText(["Buy bread", "Buy oat milk"]);

  // From the search field too.
  await row(results(page), "Buy bread").getByTestId("task-title").click();
  await title.fill("Buy rye bread");
  await field(page).focus();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("task-editor")).toHaveCount(0);
  await expect(field(page)).toBeVisible();
  await expect(titles(results(page))).toHaveText(["Buy rye bread", "Buy oat milk"]);
  await page.keyboard.press("Escape");
  await expect(field(page)).toHaveCount(0);
});

test("a list chosen in the Lists filter that is renamed or deleted meanwhile leaves the filter", async ({ freshPage: page }) => {
  await openApp(page);
  const home = await addList(page, "Home");
  const work = await addList(page, "Work");
  await addTask(page, "Paint the door", { list: home });
  await addTask(page, "Paint the office", { list: work });
  await addTask(page, "Paint the fence");

  await page.goto("/search?test=1&q=paint&list=Home&list=Work&list=My%20Tasks");
  await expect(page.getByRole("button", { name: "Lists: 3 lists" })).toBeVisible();
  // Deleted: the rest stay.
  await exec(page, { DeleteList: { list: work } });
  await expect(page.getByRole("button", { name: "Lists: 2 lists" })).toBeVisible();
  await expect(page).toHaveURL(/q=paint&list=Home&list=My\+Tasks$/);
  // My Tasks renamed (its key stays): the filter follows the new name.
  await exec(page, { RenameList: { list: "MyTasks", name: "Inbox" } });
  await expect(page).toHaveURL(/q=paint&list=Home&list=Inbox$/);
  await expect(titles(results(page))).toHaveText(["Paint the fence", "Paint the door"]);
  // A named list renamed is another list now: dropped, and with none left the filter is All lists.
  await page.goto("/search?test=1&q=paint&list=Home");
  await expect(page.getByRole("button", { name: "Lists: Home" })).toBeVisible();
  await exec(page, { RenameList: { list: home, name: "House" } });
  await expect(page.getByRole("button", { name: "Lists: All lists" })).toBeVisible();
  await expect(page).toHaveURL(/\/search\?test=1&q=paint$/);
  // Names in the address that name no list never show.
  await page.goto("/search?test=1&q=paint&list=Gone");
  await expect(page.getByRole("button", { name: "Lists: All lists" })).toBeVisible();
  await expect(page).toHaveURL(/\/search\?test=1&q=paint$/);
});

test("a completed result stays in place for a moment, then leaves; Undo meanwhile keeps it", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Buy milk");
  await addTask(page, "Buy bread");
  await page.keyboard.press("Control+f");
  await field(page).fill("buy");
  await expect(titles(results(page))).toHaveText(["Buy bread", "Buy milk"]);
  const held = results(page).locator("[data-testid=task-row][aria-hidden=true]");
  await row(results(page), "Buy bread").getByRole("button", { name: "Mark complete" }).click();
  // Checked, in its place, then gone.
  await expect(held).toHaveCount(1);
  await expect(titles(results(page))).toHaveText(["Buy bread", "Buy milk"]);
  await expect(held).toHaveCount(0);
  await expect(titles(results(page))).toHaveText(["Buy milk"]);

  await row(results(page), "Buy milk").getByRole("button", { name: "Mark complete" }).click();
  await expect(held).toHaveCount(1);
  await page.keyboard.press("Control+z");
  await expect(row(results(page), "Buy milk").getByRole("button", { name: "Mark complete" })).toBeVisible();
  await expect(held).toHaveCount(0);
  await expect(titles(results(page))).toHaveText(["Buy milk"]);
});

test("a parent in the results can't repeat, and completing it counts its open subtasks", async ({ freshPage: page }) => {
  await openApp(page);
  const parent = await addTask(page, "Errands");
  await addTask(page, "Post office", { parent });
  await addTask(page, "Bank", { parent });
  const done = await addTask(page, "Library", { parent });
  await exec(page, { Complete: { id: done } });
  await addTask(page, "Lone errand");

  await page.keyboard.press("Control+f");
  await field(page).fill("errand");
  await expect(titles(results(page))).toHaveText(["Lone errand", "Errands"]);
  // As in a list: Repeat is offered on a task without subtasks only.
  await row(results(page), "Lone errand").getByTestId("task-title").click();
  await expect(results(page).getByRole("button", { name: "Repeat" })).toBeEnabled();
  await page.keyboard.press("Escape");
  await row(results(page), "Errands").getByTestId("task-title").click();
  await expect(results(page).getByRole("button", { name: "Repeat" })).toBeDisabled();
  await page.keyboard.press("Escape");

  await row(results(page), "Errands").getByRole("button", { name: "Mark complete" }).click();
  await expect(snack(page, "3 tasks completed")).toBeVisible();
});

test("the shortcuts dialog lists Ctrl+F", async ({ freshPage: page }) => {
  await openApp(page);
  await page.keyboard.press("Control+/");
  await expect(page.getByRole("dialog").getByText("Ctrl+F")).toBeVisible();
});
