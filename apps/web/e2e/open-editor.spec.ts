// An open editor keeps what was typed: when the page goes with Back, and when another device takes its task away.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { NewTask } from "../src/core/generated/NewTask";
import { expect, openApp, test } from "./fixtures";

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
  await page.getByTestId("task-row").filter({ has: page.getByTestId("task-title").filter({ hasText: /^Task$/ }) }).click();
  await titleBox(page).fill("Typed");
  await exec(page, { MoveTask: { id, to: { list: { Named: "Work" }, parent: null, after: null } } });
  await addTask(page, "Task seen");
  await expect(row(page.locator("body"), "Task seen")).toBeVisible();
  await expect(titleBox(page)).toHaveValue("Typed");
  await expect(page.getByTestId("task-title").filter({ hasText: /^Task$/ })).toHaveCount(0, { timeout: 1000 });
});
