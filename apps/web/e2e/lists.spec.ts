// The single-list page: the title's dropdown, each list's address, the board's card titles, rename, delete and a stale
// address; and Starred's sort.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListKey } from "../src/core/generated/ListKey";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);
const addList = async (page: Page, name: string) => ((await exec(page, { CreateList: { name } })) as { List: ListKey }).List;
const addTask = (page: Page, title: string, x: { list?: ListKey; when?: When; deadline?: string; starred?: boolean } = {}) =>
  exec(page, { AddTask: { list: x.list ?? "MyTasks", parent: null, title, details: "", when: x.when ?? null, deadline: x.deadline ?? null, starred: x.starred ?? false, repeat: null } });

const sidebar = (page: Page) => page.getByRole("navigation", { name: "Sidebar" });
const cards = (page: Page) => page.getByTestId("list-card");
const titles = (page: Page) => page.getByTestId("card-title");
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
const switcher = (page: Page) => page.getByRole("button", { name: /, choose a list$/ });

test("the title's dropdown goes to Starred and to every list, each at its own address", async ({ freshPage: page }) => {
  await openApp(page);
  await addList(page, "Home stuff");
  await exec(page, { RenameList: { list: "MyTasks", name: "Inbox" } });
  await addTask(page, "Inbox task");
  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  await expect(titles(page)).toHaveText(["Starred"]);

  await switcher(page).click();
  await expect(page.getByRole("menuitemradio")).toHaveText([/Starred$/, /Inbox$/, /Home stuff$/]);
  await expect(page.getByRole("menuitemradio", { name: "Starred" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("menuitemradio", { name: "Home stuff" }).click();
  await expect(page).toHaveURL(/\/list\/Home%20stuff\?test=1$/);
  await expect(titles(page)).toHaveText(["Home stuff"]);
  await expect(cards(page)).toHaveCount(1);

  // A new page each time: Back returns.
  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Inbox" }).click();
  await expect(page).toHaveURL(/\/list\/Inbox\?test=1$/);
  await expect(rowTitles(cards(page))).toHaveText(["Inbox task"]);
  await page.goBack();
  await expect(titles(page)).toHaveText(["Home stuff"]);
  await page.goBack();
  await expect(titles(page)).toHaveText(["Starred"]);
});

test("a card's title on the board opens the list's page, with the full card; names match ignoring case", async ({ freshPage: page }) => {
  await openApp(page);
  const home = await addList(page, "Home");
  const done = (await addTask(page, "Finished", { list: home })) as { Task: string };
  await exec(page, { Complete: { id: done.Task } });
  await expect(titles(page)).toHaveText(["My Tasks", "Home"]);

  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(page).toHaveURL(/\/list\/Home\?test=1$/);
  const c = cards(page);
  await expect(c).toHaveCount(1);
  // Adding, the completed section and the list's menu, as on the board.
  await c.getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("Added here");
  await page.keyboard.press("Escape");
  await expect(rowTitles(c)).toContainText(["Added here"]);
  await expect(c.getByRole("button", { name: /Completed/ })).toBeVisible();
  await c.getByRole("button", { name: "List options" }).click();
  await expect(page.getByRole("menuitem", { name: "Rename list" })).toBeVisible();
  await page.keyboard.press("Escape");

  // By its address, in any case: the address takes the list's own spelling.
  await page.goto("/list/home?test=1");
  await expect(titles(page)).toHaveText(["Home"]);
  await expect(page).toHaveURL(/\/list\/Home\?test=1$/);
});

test("renaming a list on its page replaces the address; deleting it goes to the board", async ({ freshPage: page }) => {
  await openApp(page);
  await addList(page, "Home");
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(page).toHaveURL(/\/list\/Home\?test=1$/);
  const length = await page.evaluate(() => history.length);

  await cards(page).getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitem", { name: "Rename list" }).click();
  await page.getByLabel("Enter name").fill("House");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page).toHaveURL(/\/list\/House\?test=1$/);
  await expect(titles(page)).toHaveText(["House"]);
  expect(await page.evaluate(() => history.length)).toBe(length);
  await expect(page.getByText("List not found")).toHaveCount(0);

  await cards(page).getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitem", { name: "Delete list" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(titles(page)).toHaveText(["My Tasks"]);
  await expect(page.getByText("List not found")).toHaveCount(0);
  await expect(page.getByText(/on another device/)).toHaveCount(0);
});

test("My Tasks renamed elsewhere while its page shows: the page follows the new name", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Inbox task");
  await page.goto("/list/My%20Tasks?test=1");
  await expect(titles(page)).toHaveText(["My Tasks"]);
  // Not through the page's own menu (another device, or Taskwarrior): only the lists know the new name.
  await exec(page, { RenameList: { list: "MyTasks", name: "Inbox" } });
  await expect(page).toHaveURL(/\/list\/Inbox\?test=1$/);
  await expect(titles(page)).toHaveText(["Inbox"]);
  await expect(rowTitles(cards(page))).toHaveText(["Inbox task"]);
});

test("a list renamed or deleted elsewhere while its page shows: the board, saying so", async ({ freshPage: page }) => {
  await openApp(page);
  const home = await addList(page, "Home");
  const work = await addList(page, "Work");
  const message = page.getByTestId("snackbar").filter({ hasText: "This list was renamed or deleted on another device" });
  // Not through the page's own menu (another device, or Taskwarrior): only the lists know.
  await page.goto("/list/Home?test=1");
  await expect(titles(page)).toHaveText(["Home"]);
  await exec(page, { RenameList: { list: home, name: "House" } });
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(message).toBeVisible();
  await expect(titles(page)).toHaveText(["My Tasks", "House", "Work"]);

  await page.goto("/list/Work?test=1");
  await expect(titles(page)).toHaveText(["Work"]);
  await exec(page, { DeleteList: { list: work } });
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(message).toBeVisible();
});

test("lists named \".\" and \"..\" have addresses of their own", async ({ freshPage: page }) => {
  await openApp(page);
  const dot = await addList(page, ".");
  await addList(page, "..");
  await addTask(page, "Dot task", { list: dot });
  await expect(titles(page)).toHaveText(["My Tasks", ".", ".."]);

  await cards(page).getByRole("link", { name: ".", exact: true }).click();
  await expect(titles(page)).toHaveText(["."]);
  await expect(rowTitles(cards(page))).toHaveText(["Dot task"]);
  await page.reload();
  await expect(titles(page)).toHaveText(["."]);

  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "..", exact: true }).click();
  await expect(titles(page)).toHaveText([".."]);
  await page.reload();
  await expect(titles(page)).toHaveText([".."]);
  await expect(page.getByText("List not found")).toHaveCount(0);
  // Other names keep their plain address.
  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "My Tasks" }).click();
  await expect(page).toHaveURL(/\/list\/My%20Tasks\?test=1$/);
});

test("an address that names no list shows the board with \"List not found\"", async ({ freshPage: page }) => {
  await openApp(page);
  await page.goto("/list/Nowhere?test=1");
  await expect(page.getByTestId("snackbar")).toContainText("List not found");
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(titles(page)).toHaveText(["My Tasks"]);
});

test("Starred is sorted from its menu, with the date headings, and keeps its sort", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Banana", { starred: true, when: { AllDay: "2099-01-02" } });
  await addTask(page, "Apple", { starred: true });
  await addTask(page, "Cherry", { starred: true, when: { AllDay: "2099-01-01" } });
  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  const s = cards(page);
  await expect(rowTitles(s)).toHaveCount(3);

  await s.getByRole("button", { name: "List options" }).click();
  await expect(page.getByRole("menuitemradio")).toHaveText([/Starred recently$/, /Date$/, /Deadline$/, /Priority$/, /Title$/]);
  await expect(page.getByRole("menuitemradio", { name: "Starred recently" })).toHaveAttribute("aria-checked", "true");
  await expect(page.getByRole("menuitem", { name: /Rename|Delete/ })).toHaveCount(0);
  await page.getByRole("menuitemradio", { name: "Title" }).click();
  await expect(rowTitles(s)).toHaveText(["Apple", "Banana", "Cherry"]);

  await s.getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitemradio", { name: "Date" }).click();
  await expect(rowTitles(s)).toHaveText(["Cherry", "Banana", "Apple"]);
  await expect(s.getByTestId("date-heading")).toHaveText(["Thu, Jan 1, 2099", "Fri, Jan 2, 2099", "No date"]);

  await page.reload();
  await expect(rowTitles(cards(page))).toHaveText(["Cherry", "Banana", "Apple"]);
  await cards(page).getByRole("button", { name: "List options" }).click();
  await expect(page.getByRole("menuitemradio", { name: "Date" })).toHaveAttribute("aria-checked", "true");
});

test("after choosing in the title's dropdown, by keyboard or mouse, the new page's title has the focus", async ({ freshPage: page }) => {
  await openApp(page);
  await addList(page, "Home");
  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  await expect(titles(page)).toHaveText(["Starred"]);

  // Keyboard: the menu opens on Starred; the next item is My Tasks.
  await switcher(page).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitemradio", { name: "Starred" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/list\/My%20Tasks\?test=1$/);
  await expect(page.getByRole("button", { name: "My Tasks, choose a list" })).toBeFocused();

  // The page already shown, by keyboard: the title keeps the focus.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitemradio", { name: "Starred" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page).toHaveURL(/\/list\/My%20Tasks\?test=1$/);
  await expect(page.getByRole("button", { name: "My Tasks, choose a list" })).toBeFocused();

  // Mouse, to another list.
  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Home" }).click();
  await expect(page).toHaveURL(/\/list\/Home\?test=1$/);
  await expect(page.getByRole("button", { name: "Home, choose a list" })).toBeFocused();

  // The page already shown, by mouse.
  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Home" }).click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Home, choose a list" })).toBeFocused();
});

test("on a list's page its row in the sidebar is the current page, also after a rename; a click still ticks it", async ({ freshPage: page }) => {
  await openApp(page);
  await addList(page, "Home");
  await addList(page, "Work");
  const rows = sidebar(page).getByRole("listitem");
  const row = (name: string) => rows.filter({ has: page.getByRole("checkbox", { name, exact: true }) });
  const current = sidebar(page).locator("[aria-current=page]");
  await expect(rows).toHaveCount(3);
  // The board: only All tasks.
  await expect(current).toHaveCount(1);
  await expect(sidebar(page).getByRole("link", { name: "All tasks" })).toHaveAttribute("aria-current", "page");

  // By its address in another case, as the page finds it.
  await page.goto("/list/home?test=1");
  await expect(titles(page)).toHaveText(["Home"]);
  await expect(row("Home")).toHaveAttribute("aria-current", "page");
  await expect(current).toHaveCount(1);

  // Renamed on its page: the row follows.
  await cards(page).getByRole("button", { name: "List options" }).click();
  await page.getByRole("menuitem", { name: "Rename list" }).click();
  await page.getByLabel("Enter name").fill("House");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page).toHaveURL(/\/list\/House\?test=1$/);
  await expect(row("House")).toHaveAttribute("aria-current", "page");
  await expect(current).toHaveCount(1);

  // A click on the current row still hides or shows the list on the board.
  const box = row("House").getByRole("checkbox");
  await expect(box).toBeChecked();
  await row("House").getByText("House", { exact: true }).click();
  await expect(box).not.toBeChecked();
  await expect(row("House")).toHaveAttribute("aria-current", "page");
  await row("House").getByText("House", { exact: true }).click();
  await expect(box).toBeChecked();

  // My Tasks renamed: its page by the new name.
  await exec(page, { RenameList: { list: "MyTasks", name: "Inbox" } });
  await page.goto("/list/Inbox?test=1");
  await expect(titles(page)).toHaveText(["Inbox"]);
  await expect(row("Inbox")).toHaveAttribute("aria-current", "page");
  await expect(current).toHaveCount(1);

  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toHaveAttribute("aria-current", "page");
  await expect(current).toHaveCount(1);
});
