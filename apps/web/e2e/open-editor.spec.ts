// An open editor keeps what was typed: when the page goes with Back, and when another device takes its task away.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { NewTask } from "../src/core/generated/NewTask";
import { expect, openApp, settle, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);
async function addTask(page: Page, title: string, extra: Partial<NewTask> = {}): Promise<string> {
  const out = await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null, ...extra } });
  return (out as { Task: string }).Task;
}
const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const row = (scope: Locator, title: string) => scope.getByTestId("task-row").filter({ hasText: title });
const titleOf = (page: Page, t: RegExp) => page.getByTestId("task-title").filter({ hasText: t });
const titleBox = (page: Page) => page.getByPlaceholder("Title");
const task = (page: Page, id: string) => page.evaluate((taskId) => window.__velvet!.call<{ title: string } | null>({ op: "task", taskId }), id);
const link = (page: Page, name: string) => page.getByRole("navigation", { name: "Sidebar" }).getByRole("link", { name });

for (const where of ["Starred", "Agenda", "search"] as const) {
  test(`Back saves an open edit in ${where}`, async ({ freshPage: page }) => {
    await openApp(page);
    const id = await addTask(page, "Task", { starred: true, when: { AllDay: "2031-05-06" } });
    if (where === "search") {
      await page.getByRole("button", { name: "Search" }).click();
      await page.keyboard.type("Task");
    } else await link(page, where).click();
    const scope = where === "search" ? page.getByRole("main") : card(page, where);
    await settle(page); // a click on a row still sliding into place can miss it
    await row(where === "search" ? page.locator("body") : scope, "Task").first().click();
    await titleBox(page).fill("Typed");
    await page.goBack();
    await expect(titleBox(page)).toHaveCount(0);
    await expect.poll(async () => (await task(page, id))?.title, { timeout: 4000 }).toBe("Typed");
  });
}

for (const how of ["completes", "moves", "deletes"] as const) {
  test(`a list card keeps an open edit when another device ${how} the task`, async ({ freshPage: page }) => {
    await openApp(page);
    await exec(page, { CreateList: { name: "Work" } });
    await addTask(page, "Other");
    const id = await addTask(page, "Task");
    await settle(page); // a click on a row still sliding into place can miss it
    await row(card(page), "Task").click();
    await titleBox(page).fill("Typed");
    await exec(page, how === "completes" ? { Complete: { id } } : how === "deletes" ? { DeleteTask: { id } } : { MoveTask: { id, to: { list: { Named: "Work" }, parent: null, after: null } } });
    await exec(page, { CreateList: { name: "Seen" } });
    await expect(card(page, "Seen")).toBeVisible();
    await page.waitForTimeout(300);
    await expect(titleBox(page)).toHaveValue("Typed", { timeout: 1000 });
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("task-editor")).toHaveCount(0);
    if (how === "deletes") await expect(page.getByTestId("snackbar")).toHaveText(/no longer exists/);
    else expect((await task(page, id))?.title).toBe("Typed");
    await expect(card(page).locator("[data-testid=task-row]:not([aria-hidden=true])").getByTestId("task-title").filter({ hasText: /^(Task|Typed)$/ })).toHaveCount(0);
  });

  test(`a list card keeps an open edit of a subtask when another device ${how} its parent`, async ({ freshPage: page }) => {
    await openApp(page);
    await exec(page, { CreateList: { name: "Work" } });
    await addTask(page, "Other");
    const parent = await addTask(page, "Parent");
    const id = await addTask(page, "Child", { parent });
    await settle(page); // a click on a row still sliding into place can miss it
    await row(card(page), "Child").last().click();
    await titleBox(page).fill("Typed");
    await exec(page, how === "completes" ? { Complete: { id: parent } } : how === "deletes" ? { DeleteTask: { id: parent } } : { MoveTask: { id: parent, to: { list: { Named: "Work" }, parent: null, after: null } } });
    await exec(page, { CreateList: { name: "Seen" } });
    await expect(card(page, "Seen")).toBeVisible();
    await page.waitForTimeout(300);
    await expect(titleBox(page)).toHaveValue("Typed", { timeout: 1000 });
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("task-editor")).toHaveCount(0);
    if (how !== "deletes") expect((await task(page, id))?.title).toBe("Typed");
  });
}

test("the agenda shows an edited task once when its date changes elsewhere", async ({ freshPage: page }) => {
  await openApp(page);
  const id = await addTask(page, "Task", { when: { AllDay: "2031-05-06" } });
  await addTask(page, "Other", { when: { AllDay: "2031-05-06" } });
  await link(page, "Agenda").click();
  await settle(page); // a click on a row still sliding into place can miss it
  await titleOf(page, /^Task$/).click();
  await titleBox(page).fill("Typed");
  await exec(page, { UpdateTask: { id, patch: { when: { AllDay: "2031-05-08" } } } });
  await addTask(page, "Seen", { when: { AllDay: "2031-05-06" } });
  await expect(row(card(page, "Agenda"), "Seen")).toBeVisible();
  await expect(titleBox(page)).toHaveValue("Typed");
  await expect(titleOf(page, /^Task$/)).toHaveCount(0, { timeout: 1000 });
  await page.keyboard.press("Enter");
  await expect(card(page, "Agenda").getByTestId("task-title")).toHaveText(["Seen", "Other", "Typed"]);
});

test("search shows an edited task once when it moves elsewhere", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Work" } });
  const id = await addTask(page, "Task");
  await addTask(page, "Task other");
  await page.goto("/search?test=1&q=task");
  await settle(page); // a click on a row still sliding into place can miss it
  await page.getByTestId("task-row").filter({ has: page.getByTestId("task-title").filter({ hasText: /^Task$/ }) }).click();
  await titleBox(page).fill("Typed");
  await exec(page, { MoveTask: { id, to: { list: { Named: "Work" }, parent: null, after: null } } });
  await addTask(page, "Task seen");
  await expect(row(page.locator("body"), "Task seen")).toBeVisible();
  await expect(titleBox(page)).toHaveValue("Typed");
  await expect(page.getByTestId("task-title").filter({ hasText: /^Task$/ })).toHaveCount(0, { timeout: 1000 });
});

test("the editor stars a new task and one there is, and so does the Create dialog", async ({ freshPage: page }) => {
  await openApp(page);
  const star = (scope: Page | Locator) => scope.getByRole("button", { name: "Star task" });
  const editor = page.getByTestId("task-editor");
  await card(page).getByRole("button", { name: "Add a task" }).click();
  await titleBox(page).fill("One");
  await star(editor).click();
  await expect(star(editor)).toHaveAttribute("aria-pressed", "true");
  await expect(titleBox(page)).toBeFocused();
  await page.keyboard.press("Enter");
  // The next one starts without.
  await expect(titleBox(page)).toHaveValue("");
  await expect(star(editor)).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Escape");
  await expect(star(row(card(page), "One"))).toHaveAttribute("aria-pressed", "true");

  await settle(page);
  await titleOf(page, /^One$/).click();
  await star(editor).click();
  await page.keyboard.press("Enter");
  await expect(editor).toHaveCount(0);
  await expect(star(row(card(page), "One"))).toHaveAttribute("aria-pressed", "false");

  // Adding from Starred starts with it, and can leave it out.
  await link(page, "Starred").click();
  await card(page, "Starred").getByRole("button", { name: /^Add/ }).click();
  await expect(star(editor)).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Create", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox", { name: "Title" }).fill("Two");
  await star(dialog).click();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(card(page, "Starred").getByTestId("task-title")).toHaveText(["Two"]);
});

for (const where of ["list", "search"] as const) {
  test(`another list chosen in the editor moves the task on save (${where})`, async ({ freshPage: page }) => {
    await openApp(page);
    await exec(page, { CreateList: { name: "Work" } });
    await addTask(page, "Task");
    if (where === "search") await page.goto("/search?test=1&q=t");
    await settle(page);
    await titleOf(page, /^Task$/).click();
    await titleBox(page).fill("Typed");
    await page.getByRole("combobox", { name: "List" }).click();
    await page.getByRole("option", { name: "Work" }).click();
    await expect(titleBox(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("task-editor")).toHaveCount(0);
    await expect(page.getByTestId("snackbar")).toHaveText(/Task moved to Work/);
    if (where === "search") await page.goto("/?test=1");
    await expect(card(page, "Work").getByTestId("task-title")).toHaveText(["Typed"]);
    await expect(card(page).getByTestId("task-title")).toHaveCount(0);
  });
}

test("a list not chosen in the editor doesn't undo another device's move", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Work" } });
  const id = await addTask(page, "Task");
  await settle(page);
  await titleOf(page, /^Task$/).click();
  await titleBox(page).fill("Typed");
  await exec(page, { MoveTask: { id, to: { list: { Named: "Work" }, parent: null, after: null } } });
  await expect(card(page, "Work").getByTestId("task-title")).toHaveText(["Task"]);
  await page.keyboard.press("Enter");
  await expect(card(page, "Work").getByTestId("task-title")).toHaveText(["Typed"]);
});
