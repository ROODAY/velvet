// An open editor keeps what was typed: when the page goes (Back, a reload, closing it), and when another device takes its task away.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { NewTask } from "../src/core/generated/NewTask";
import type { SignInStep } from "../src/engine/rpc";
import { TEST_PASSWORD, expect, openApp, pairedDevice, routeSync, settle, test } from "./fixtures";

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

// ---- the page goes with an editor open (src/tasks/drafts.ts) ----

const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task.title);
  });
const drafts = (page: Page) => page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith("velvet.drafts.")).length);
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call({ op: "sync" }));
async function typeNew(page: Page, title: string) {
  await page.getByRole("button", { name: "Add a task" }).first().click();
  await titleBox(page).fill(title);
}
async function typeEdit(page: Page, title: string, typed: string) {
  await settle(page); // a click on a row still sliding into place can miss it
  await titleOf(page, new RegExp(`^${title}$`)).click();
  await titleBox(page).fill(typed);
}
/** What the back/forward cache does, which Playwright's browsers have off: the page goes, and may come back as it was. */
const cached = (page: Page, event: "pagehide" | "pageshow") => page.evaluate((e) => void window.dispatchEvent(new PageTransitionEvent(e, { persisted: true })), event);
/** Call before `openApp`: the app's pages end as in a crash, without a word. */
const noPagehide = (page: Page) =>
  page.context().addInitScript(() => {
    for (const type of ["pagehide", "visibilitychange"]) window.addEventListener(type, (e) => e.stopImmediatePropagation(), true);
  });
/** Leaves the drafts of a page that is gone, "Secret" in them, as if they couldn't be saved yet. */
async function leftSecret(page: Page) {
  const other = await page.context().newPage();
  await openApp(other);
  await typeNew(other, "Secret");
  const stored = await page.evaluate(() => localStorage.getItem(Object.keys(localStorage).find((k) => k.startsWith("velvet.drafts."))!)!);
  expect(stored).toContain("Secret");
  await titleBox(other).fill("");
  await other.close();
  await page.evaluate((s) => localStorage.setItem("velvet.drafts.left", s), stored);
  expect(await drafts(page)).toBe(1);
}
/** Reloads, leaves or closes the page; returns the one to go on with. */
async function go(page: Page, how: "reload" | "leave" | "close"): Promise<Page> {
  if (how === "reload") await page.reload();
  else if (how === "leave") await page.goto("about:blank");
  else {
    const next = await page.context().newPage(); // the browser stays open
    await page.close(); // not runBeforeUnload, with which Playwright's WebKit leaves the page open
    return next;
  }
  return page;
}

for (const worker of ["shared", "fallback"] as const) {
  for (const how of ["reload", "leave", "close"] as const) {
    for (const what of ["a new task", "an edited title"] as const) {
      test(`${what} typed in an open editor is saved after a ${how} (${worker} worker)`, async ({ freshPage: page }) => {
        if (worker === "fallback") await page.context().addInitScript(() => delete (window as unknown as { SharedWorker?: unknown }).SharedWorker);
        await openApp(page);
        if (what === "a new task") await typeNew(page, "Typed");
        else {
          await addTask(page, "Before");
          await typeEdit(page, "Before", "Typed");
        }
        page = await go(page, how);
        await openApp(page);
        await expect(titleOf(page, /^Typed$/)).toHaveCount(1);
        await expect(titleBox(page)).toHaveCount(0);
        await expect.poll(() => drafts(page)).toBe(0);
        expect(await titles(page)).toEqual(["Typed"]);
      });
    }
  }
}

for (const worker of ["shared", "fallback"] as const) {
  for (const what of ["a new task", "an edited title"] as const) {
    test(`${what} typed in an open editor is saved after the page ends without a pagehide (${worker} worker)`, async ({ freshPage: page }) => {
      if (worker === "fallback") await page.context().addInitScript(() => delete (window as unknown as { SharedWorker?: unknown }).SharedWorker);
      await noPagehide(page);
      await openApp(page);
      if (what === "a new task") await typeNew(page, "Typed");
      else {
        await addTask(page, "Before");
        await typeEdit(page, "Before", "Typed");
      }
      page = await go(page, "close");
      await openApp(page);
      await expect(titleOf(page, /^Typed$/)).toHaveCount(1);
      await expect.poll(() => drafts(page)).toBe(0);
      expect(await titles(page)).toEqual(["Typed"]);
    });
  }
}

test("an editor saved or cancelled leaves nothing, also when the page ends right after", async ({ freshPage: page }) => {
  await noPagehide(page);
  await openApp(page);
  await addTask(page, "Task");
  await typeEdit(page, "Task", "Saved");
  expect(await drafts(page)).toBe(1);
  await page.keyboard.press("Enter");
  await expect(titleBox(page)).toHaveCount(0);
  expect(await drafts(page)).toBe(0);
  await typeNew(page, "Cancelled");
  await expect.poll(() => drafts(page)).toBe(1); // it wrote just before
  await titleBox(page).fill("");
  await page.keyboard.press("Escape");
  await expect(titleBox(page)).toHaveCount(0);
  expect(await drafts(page)).toBe(0);
  page = await go(page, "close");
  await openApp(page);
  expect(await drafts(page)).toBe(0);
  expect(await titles(page)).toEqual(["Saved"]);
});

for (const how of ["reload", "close", "crash"] as const) {
  test(`what is typed in the Create dialog is saved after a ${how}`, async ({ freshPage: page }) => {
    if (how === "crash") await noPagehide(page);
    await openApp(page);
    await page.getByRole("button", { name: "Create", exact: true }).click();
    await page.getByRole("textbox", { name: "Title" }).fill("Typed");
    await page.getByRole("textbox", { name: "Description" }).fill("More");
    await page.getByRole("checkbox", { name: "All day" }).check();
    await expect.poll(() => drafts(page)).toBe(1);
    await page.waitForTimeout(400); // what changed last is written a little later
    page = await go(page, how === "crash" ? "close" : how);
    await openApp(page);
    await expect(titleOf(page, /^Typed$/)).toHaveCount(1);
    await expect(row(card(page), "Typed")).toContainText("More");
    await expect.poll(() => drafts(page)).toBe(0);
    expect(await titles(page)).toEqual(["Typed"]);
  });
}

test("the Create dialog saved or closed leaves nothing, also when the page ends right after", async ({ freshPage: page }) => {
  await noPagehide(page);
  await openApp(page);
  const open = async (title: string) => {
    await page.getByRole("button", { name: "Create", exact: true }).click();
    await page.getByRole("textbox", { name: "Title" }).fill(title);
    await expect.poll(() => drafts(page)).toBe(1);
  };
  await open("Saved");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => drafts(page), { intervals: [20] }).toBe(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await open("Closed");
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await expect.poll(() => drafts(page), { intervals: [20] }).toBe(0);
  page = await go(page, "close");
  await openApp(page);
  expect(await drafts(page)).toBe(0);
  expect(await titles(page)).toEqual(["Saved"]);
});

test("an open tab saves what one that is closed left", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Before");
  const other = await page.context().newPage();
  await openApp(other);
  await typeEdit(other, "Before", "Typed");
  await page.waitForTimeout(500);
  expect(await titles(page)).toEqual(["Before"]);
  await other.close();
  await expect(titleOf(page, /^Typed$/)).toHaveCount(1);
  await expect.poll(() => drafts(page)).toBe(0);
});

test("an editor with nothing to save leaves nothing", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Task");
  await typeEdit(page, "Task", "Task");
  await cached(page, "pagehide");
  expect(await drafts(page)).toBe(0);
  await titleBox(page).fill(" ");
  await cached(page, "pagehide");
  expect(await drafts(page)).toBe(0);
});

test("a new tab leaves the editor open in another alone", async ({ freshPage: page }) => {
  await openApp(page);
  await typeNew(page, "Mine");
  const other = await page.context().newPage();
  await openApp(other);
  await typeNew(other, "Other");
  const third = await go(other, "close");
  await openApp(third);
  await expect.poll(() => titles(third)).toEqual(["Other"]);
  await expect(titleBox(page)).toHaveValue("Mine");
  await expect.poll(() => drafts(page)).toBe(1);
  expect(await titles(page)).toEqual(["Other"]);
  await titleBox(page).press("Escape");
  await expect.poll(() => titles(page)).toEqual(["Mine", "Other"]);
  await expect.poll(() => drafts(page)).toBe(0);
});

test("a page back from the back/forward cache goes on with its editor", async ({ freshPage: page }) => {
  await openApp(page);
  await typeNew(page, "Typed");
  await cached(page, "pagehide");
  expect(await drafts(page)).toBe(1);
  await cached(page, "pageshow");
  await expect(titleBox(page)).toHaveValue("Typed");
  await titleBox(page).fill("Typed more");
  await titleBox(page).press("Escape");
  await expect(titleBox(page)).toHaveCount(0);
  await expect.poll(() => drafts(page)).toBe(0);
  await page.reload();
  await openApp(page);
  await expect(titleOf(page, /^Typed/)).toHaveText(["Typed more"]);
});

test("a page back from the back/forward cache doesn't save again what a new page saved", async ({ freshPage: page }) => {
  await openApp(page);
  await typeNew(page, "Typed");
  await cached(page, "pagehide");
  const other = await page.context().newPage();
  await openApp(other);
  await expect(titleOf(other, /^Typed$/)).toHaveCount(1);
  await expect.poll(() => drafts(other)).toBe(0);
  await cached(page, "pageshow");
  await expect(titleBox(page)).toHaveCount(0);
  await expect(titleOf(page, /^Typed$/)).toHaveCount(1);
  expect(await drafts(other)).toBe(0);
  expect(await titles(other)).toEqual(["Typed"]);
});

test("a save still waiting for a sync when the page goes is done once", async ({ freshPage: page, syncServer }) => {
  await routeSync(page, syncServer);
  await openApp(page);
  await sync(page);
  // Every sync request from here on stays unanswered, until the page is gone.
  let hold = true;
  let held = 0;
  await page.route("**/sync/**", (route) => (hold ? void held++ : route.fallback()));
  await page.evaluate(() => void window.__velvet!.call({ op: "sync" }).catch(() => undefined));
  await expect.poll(() => held).toBeGreaterThan(0);
  await typeNew(page, "One");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("saving-task")).toHaveCount(1);
  await page.keyboard.type("Two");
  await page.goto("about:blank");
  hold = false;
  await openApp(page);
  await expect.poll(async () => (await titles(page)).sort()).toEqual(["One", "Two"]);
  await expect.poll(() => drafts(page)).toBe(0);
  expect((await titles(page)).sort()).toEqual(["One", "Two"]);
});

test("what was typed gives way to a newer change from another device", async ({ freshPage: page }) => {
  await openApp(page);
  const id = await addTask(page, "Task");
  await sync(page);
  const phone = await pairedDevice(page);
  await typeEdit(page, "Task", "Typed");
  await page.getByPlaceholder("Details").fill("Typed details");
  await page.goto("about:blank");
  await exec(phone, { UpdateTask: { id, patch: { title: "Newer" } } });
  await sync(phone);
  await openApp(page);
  await expect.poll(() => task(page, id)).toMatchObject({ title: "Newer", details: "Typed details" });
  await expect.poll(() => drafts(page)).toBe(0);
  expect(await task(page, id)).toMatchObject({ title: "Newer", details: "Typed details" });
  await phone.context().close();
});

test("removing this device's data removes what another tab left", async ({ freshPage: page }) => {
  await openApp(page);
  await leftSecret(page);
  await page.evaluate(() => window.__velvet!.call({ op: "signOut", removeData: true }));
  await expect.poll(() => drafts(page)).toBe(0);
});

test("removing this device's data removes what is typed in another tab", async ({ freshPage: page }) => {
  await openApp(page);
  const other = await page.context().newPage();
  await openApp(other);
  await typeNew(other, "Secret");
  await expect.poll(() => drafts(page)).toBe(1);
  await page.evaluate(() => window.__velvet!.call({ op: "signOut", removeData: true }));
  await expect.poll(() => drafts(page)).toBe(0);
  await expect(titleBox(other)).toHaveCount(0);
  await other.close();
  expect(await drafts(page)).toBe(0);
});

test("what was typed doesn't go to another account", async ({ freshPage: page }) => {
  await openApp(page);
  await leftSecret(page);
  await page.evaluate(async (password) => {
    const velvet = window.__velvet!;
    await velvet.call({ op: "signOut", removeData: false });
    let step = await velvet.call<SignInStep>({ op: "signup", server: `${location.origin}/sync`, email: `t-${crypto.randomUUID()}@example.test`, password, invite: null });
    while (step.step !== "done") {
      if (step.step !== "words" && step.step !== "other_account") throw new Error(`signup stopped at the ${step.step} step`);
      step = await velvet.call<SignInStep>({ op: "signInContinue", choice: step.step === "words" ? "words_saved" : "remove_local" });
    }
  }, TEST_PASSWORD);
  await expect.poll(() => drafts(page)).toBe(0);
  await page.reload();
  await openApp(page);
  expect(await titles(page)).toEqual([]);
});
