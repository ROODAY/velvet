import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListView } from "../src/core/generated/ListView";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import { expect, holdMoves, openApp, settle, test } from "./fixtures";

// A wide window shows every card at full width, as these drags assume. The off-to-the-side test below sets its own
// (narrow) size.
test.beforeEach(async ({ freshPage }, testInfo) => {
  if (testInfo.title.includes("off to the side")) return;
  await freshPage.setViewportSize({ width: 2560, height: 1200 });
});

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

async function addTask(page: Page, title: string, extra: { parent?: string; repeat?: RepeatRule; list?: "MyTasks" | { Named: string } } = {}): Promise<string> {
  const when = extra.repeat ? { AllDay: "2030-01-01" } : null;
  const out = await exec(page, {
    AddTask: { list: extra.list ?? "MyTasks", parent: extra.parent ?? null, title, details: "", when, deadline: null, starred: false, repeat: extra.repeat ?? null },
  });
  return (out as { Task: string }).Task;
}

const daily: RepeatRule = { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" };
const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rows = (scope: Locator) => scope.getByTestId("task-row");
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
const row = (scope: Locator, title: string) => rows(scope).filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });
const view = (page: Page, key: "MyTasks" | { Named: string } = "MyTasks") => page.evaluate((k) => window.__velvet!.call<ListView>({ op: "listView", key: k }), key);

/**
 * dnd-kit works out the drop target on animation frames after the pointer events; a release right after the last
 * move can land on the previous target or use the previous pointer position (seen in WebKit). The product marks the
 * row or card that is currently the drop target with `data-drop-over`, so wait for that mark on the expected target;
 * then let two frames pass, so the drag state (pointer delta) that `onDragEnd` reads has caught up with the pointer.
 */
async function settled(target: Locator) {
  // The mark is on the sortable wrapper around a row, or on the card itself.
  await expect(target.locator("xpath=ancestor-or-self::*[@data-drop-over]")).toHaveCount(1);
  await target.page().evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
}

/** A mouse drag from a point inside `source` to a point inside `target`, offset by `dx`, in small steps. */
async function drag(page: Page, source: Locator, target: Locator, opts: { dx?: number; yFrac?: number; sourceX?: number; over?: Locator | null } = {}) {
  await settle(page); // rows still sliding after the setup aren't where the drop targets are
  const s = (await source.boundingBox())!;
  const t = (await target.boundingBox())!;
  const sx = s.x + (opts.sourceX ?? 150);
  const sy = s.y + s.height / 2;
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  await page.mouse.move(sx, sy + 8, { steps: 4 });
  const ex = t.x + (opts.sourceX ?? 150) + (opts.dx ?? 0);
  const ey = t.y + t.height * (opts.yFrac ?? 0.5);
  await page.mouse.move(ex, ey, { steps: 20 });
  if (opts.over !== null) await settled(opts.over ?? target);
  await page.mouse.up();
}

test("reorder within list persists", async ({ freshPage: page }) => {
  await openApp(page);
  for (const t of ["C", "B", "A"]) await addTask(page, t); // shown A, B, C
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["A", "B", "C"]);
  await drag(page, row(c, "A"), row(c, "C"), { yFrac: 0.7 });
  await expect(rowTitles(c)).toHaveText(["B", "C", "A"]);
  await expect.poll(async () => (await view(page)).open.map((n) => n.task.title)).toEqual(["B", "C", "A"]);
  await page.reload();
  await page.waitForFunction(() => window.__velvet !== undefined);
  await expect(rowTitles(card(page))).toHaveText(["B", "C", "A"]);
  // Dragging up works too.
  await drag(page, row(card(page), "A"), row(card(page), "B"), { yFrac: 0.3 });
  await expect(rowTitles(card(page))).toHaveText(["A", "B", "C"]);
});

test("drag right indents, left outdents", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Child");
  await addTask(page, "Parent"); // Parent, Child
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["Parent", "Child"]);
  await drag(page, row(c, "Child"), row(c, "Child"), { dx: 40 });
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "1");
  // The screen shows a move before the core has it.
  await expect.poll(async () => (await view(page)).open.map((n) => [n.task.title, ...n.subtasks.map((s) => s.title)])).toEqual([["Parent", "Child"]]);
  await drag(page, row(c, "Child"), row(c, "Child"), { dx: -40 });
  await expect(row(c, "Child")).toHaveAttribute("data-depth", "0");
  await expect.poll(async () => (await view(page)).open.map((n) => n.task.title)).toEqual(["Parent", "Child"]);
});

test("drag to another card moves list", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await addTask(page, "Existing", { list: { Named: "Errands" } });
  await addTask(page, "Mover");
  await addTask(page, "Stays");
  const home = card(page);
  const errands = card(page, "Errands");
  await expect(rows(errands)).toHaveCount(1);
  await expect(rowTitles(home)).toHaveText(["Stays", "Mover"]); // the rows are rendered before their positions are read
  await drag(page, row(home, "Mover"), row(errands, "Existing"), { yFrac: 0.8 });
  await expect(rowTitles(errands)).toHaveText(["Existing", "Mover"]);
  await expect(row(errands, "Mover")).toHaveAttribute("data-depth", "0"); // the way to the right is no indent
  await expect(rowTitles(home)).toHaveText(["Stays"]);
  await expect(page.getByTestId("snackbar").filter({ hasText: "Task moved to Errands" })).toBeVisible();
  // Onto the card itself (below its rows) appends.
  await drag(page, row(home, "Stays"), errands.getByTestId("card-title"), { over: errands });
  await expect(rowTitles(errands)).toHaveText(["Existing", "Mover", "Stays"]);
});

test("drag to a card scrolled off to the side moves list", async ({ freshPage: page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await openApp(page);
  await exec(page, { CreateList: { name: "Someday" } });
  await exec(page, { CreateList: { name: "Errands" } });
  for (const t of ["E3", "E2", "E1"]) await addTask(page, t, { list: { Named: "Errands" } });
  for (const t of ["M4", "M3", "M2", "M1"]) await addTask(page, t);
  const home = card(page);
  const errands = card(page, "Errands");
  // At this size three 300 px cards don't fit beside the sidebar: the last one starts past the right edge.
  await expect(card(page, "Someday")).toBeVisible();
  const vw = page.viewportSize()!.width;
  expect((await errands.boundingBox())!.x + 150).toBeGreaterThan(vw);
  // Pick up M1 and carry it to the right edge; dnd-kit's autoscroll brings the last card into view.
  await settle(page);
  const s = (await row(home, "M1").boundingBox())!;
  const sx = s.x + 150;
  const sy = s.y + s.height / 2;
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  await page.mouse.move(sx + 8, sy, { steps: 4 });
  await page.mouse.move(vw - 15, sy, { steps: 10 });
  const target = row(errands, "E2");
  let nudge = 0;
  await expect
    .poll(
      async () => {
        const b = await target.boundingBox();
        if (b !== null && b.x >= 0 && b.x + 200 <= vw - 40) return true;
        // A pixel's move at the edge: dnd-kit measures the scroller again on a move, should the page's layout have
        // changed since the drag began (WebKit sometimes didn't scroll at all without one).
        await page.mouse.move(vw - 15 - (++nudge % 2), sy);
        return false;
      },
      { timeout: 10_000 },
    )
    .toBe(true);
  const t = (await target.boundingBox())!;
  await page.mouse.move(t.x + 100, t.y + t.height * 0.75, { steps: 10 });
  await settled(target);
  await page.mouse.up();
  await expect(rows(errands)).toHaveCount(4);
  await expect(rows(home)).toHaveCount(3);
  // Released in the lower half of E2, M1 lands right after it.
  await expect(rowTitles(errands)).toHaveText(["E1", "E2", "M1", "E3"]);
  await expect(rowTitles(home)).toHaveText(["M2", "M3", "M4"]);
  await expect(page.getByTestId("snackbar").filter({ hasText: "Task moved to Errands" })).toBeVisible();
});

test("invalid indent snaps back with message", async ({ freshPage: page }) => {
  await openApp(page);
  await addTask(page, "Repeater", { repeat: daily });
  await addTask(page, "Parent"); // Parent, Repeater
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["Parent", "Repeater"]);
  await drag(page, row(c, "Repeater"), row(c, "Repeater"), { dx: 40 });
  await expect(page.getByTestId("snackbar").filter({ hasText: /repeating task can't become a subtask/ })).toBeVisible();
  await expect(row(c, "Repeater")).toHaveAttribute("data-depth", "0");
  await expect(rowTitles(c)).toHaveText(["Parent", "Repeater"]);
});

test("a drop into a sorted list shows where it was dropped, then where the list sorts it", async ({ freshPage: page }) => {
  const moves = await holdMoves(page);
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { SetListSort: { list: { Named: "Errands" }, sort: "Title" } });
  for (const t of ["B", "C"]) await addTask(page, t, { list: { Named: "Errands" } });
  await addTask(page, "A");
  const errands = card(page, "Errands");
  await expect(rowTitles(errands)).toHaveText(["B", "C"]);
  await moves.hold();
  await drag(page, row(card(page), "A"), row(errands, "C"), { yFrac: 0.8 });
  await expect(rowTitles(errands)).toHaveText(["B", "C", "A"]);
  await expect(rows(card(page))).toHaveCount(0);
  await moves.release();
  await expect(rowTitles(errands)).toHaveText(["A", "B", "C"]);
  await expect(page.getByTestId("snackbar").filter({ hasText: "Task moved to Errands" })).toBeVisible();
});

test("a move the core refuses late goes back with a message", async ({ freshPage: page }) => {
  const moves = await holdMoves(page);
  await openApp(page);
  await addTask(page, "Repeater", { repeat: daily });
  await addTask(page, "Parent"); // Parent, Repeater
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["Parent", "Repeater"]);
  await moves.hold();
  await drag(page, row(c, "Repeater"), row(c, "Repeater"), { dx: 40 });
  await expect(row(c, "Repeater")).toHaveAttribute("data-depth", "1");
  await moves.release();
  await expect(page.getByTestId("snackbar").filter({ hasText: /repeating task can't become a subtask/ })).toBeVisible();
  await expect(row(c, "Repeater")).toHaveAttribute("data-depth", "0");
});

test("moves made while the core is busy build on each other, and on changes that arrive meanwhile", async ({ freshPage: page }) => {
  const moves = await holdMoves(page);
  await openApp(page);
  for (const t of ["D", "C", "B", "A"]) await addTask(page, t);
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["A", "B", "C", "D"]);
  await moves.hold();
  await row(c, "A").focus();
  await page.keyboard.press("Control+ArrowDown");
  await expect(rowTitles(c)).toHaveText(["B", "A", "C", "D"]);
  await page.keyboard.press("Control+ArrowDown");
  await expect(rowTitles(c)).toHaveText(["B", "C", "A", "D"]);
  await addTask(page, "New"); // the core answers with views that don't have the moves yet
  await expect(rowTitles(c)).toHaveText(["New", "B", "C", "A", "D"]);
  // From here on, every order the list shows.
  await page.evaluate(() => {
    const read = () => [...document.querySelectorAll("[data-testid=task-title]")].map((e) => e.textContent).join(" ");
    const seen = new Set([read()]);
    new MutationObserver(() => seen.add(read())).observe(document.body, { childList: true, subtree: true });
    Object.assign(window, { __orders: () => [...seen] });
  });
  await moves.release();
  await expect.poll(async () => (await view(page)).open.map((n) => n.task.title)).toEqual(["New", "B", "C", "A", "D"]);
  await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  expect(await page.evaluate(() => (window as unknown as { __orders(): string[] }).__orders())).toEqual(["New B C A D"]);
});

test("rows are not draggable outside My order", async ({ freshPage: page }) => {
  await openApp(page);
  for (const t of ["C", "B", "A"]) await addTask(page, t);
  await exec(page, { SetListSort: { list: "MyTasks", sort: "Title" } });
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["A", "B", "C"]);
  await drag(page, row(c, "A"), row(c, "C"), { yFrac: 0.7, over: null }); // nothing to wait for: no drag starts
  await expect(rowTitles(c)).toHaveText(["A", "B", "C"]);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await exec(page, { SetListSort: { list: "MyTasks", sort: "MyOrder" } });
  expect((await view(page)).open.map((n) => n.task.title)).toEqual(["A", "B", "C"]);
});

test("reorder cards reorders sidebar", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { CreateList: { name: "Reading" } });
  const titles = page.getByTestId("card-title");
  const sidebarItems = page.getByRole("navigation", { name: "Sidebar" }).getByRole("listitem");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  const handle = card(page, "Reading").getByTestId("card-handle");
  await card(page, "Reading").hover();
  const h = (await handle.boundingBox())!;
  const target = (await card(page, "My Tasks").getByTestId("card-title").boundingBox())!;
  await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
  await page.mouse.down();
  await page.mouse.move(h.x + h.width / 2 - 5, h.y + h.height / 2 + 5, { steps: 3 });
  const ex = target.x + 40;
  const ey = target.y + target.height / 2;
  await page.mouse.move(ex, ey, { steps: 25 });
  await settled(card(page, "My Tasks"));
  await page.mouse.up();
  await expect(titles).toHaveText(["Reading", "My Tasks", "Errands"]);
  await expect(sidebarItems).toHaveText([/Reading/, /My Tasks/, /Errands/]);
});

/** Presses on `from` and carries the pointer to `to` in small steps, leaving it pressed. */
async function carry(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 4, from.y + 4, { steps: 3 });
  await page.mouse.move(to.x, to.y, { steps: 20 });
}
const centre = async (l: Locator) => {
  const b = (await l.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
};
const chip = (page: Page) => page.getByTestId("list-drag-chip");
const line = (page: Page) => page.getByTestId("list-drop-line");

test("a card dragged by its header stays put while a line shows where it lands, as in Google Tasks", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { CreateList: { name: "Reading" } });
  const titles = page.getByTestId("card-title");
  await expect(titles).toHaveText(["My Tasks", "Errands", "Reading"]);
  const before = await Promise.all(["My Tasks", "Errands"].map((n) => card(page, n).boundingBox()));
  const [mine, errands] = before.map((b) => b!);
  // From Reading's title to the left part of Errands: the gap between My Tasks and Errands.
  await carry(page, await centre(card(page, "Reading").getByTestId("card-title")), { x: errands.x + 40, y: errands.y + 30 });
  await expect(chip(page)).toHaveText("Reading");
  const l = (await line(page).boundingBox())!;
  expect(l.width).toBe(2);
  expect(l.x + 1).toBeGreaterThanOrEqual(mine.x + mine.width);
  expect(l.x + 1).toBeLessThanOrEqual(errands.x);
  // Nothing moves aside; the dragged card is faded where it was.
  expect(await card(page, "Errands").boundingBox()).toEqual(errands);
  await expect(card(page, "Reading")).toHaveCSS("opacity", "0.25");
  await page.mouse.up();
  await expect(titles).toHaveText(["My Tasks", "Reading", "Errands"]);
  await expect(chip(page)).toHaveCount(0);
  await expect(line(page)).toHaveCount(0);
  await expect(card(page, "Reading")).toHaveCSS("opacity", "1");
});

test("a card dropped next to where it was stays, and the header's menu button still opens its menu", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  const titles = page.getByTestId("card-title");
  const errands = (await card(page, "Errands").boundingBox())!;
  await carry(page, await centre(card(page, "My Tasks").getByTestId("card-title")), { x: errands.x + 20, y: errands.y + 30 });
  await page.mouse.up();
  await expect(titles).toHaveText(["My Tasks", "Errands"]);
  // Not within 50 ms of the drop: dnd-kit drops every click until then.
  await page.waitForTimeout(100);
  await card(page, "Errands").getByRole("button", { name: "List options" }).click();
  await expect(page.getByRole("menu")).toBeVisible();
});

test("lists are reordered by dragging them in the sidebar, without ticking or unticking them", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  await exec(page, { CreateList: { name: "Reading" } });
  const items = page.getByRole("navigation", { name: "Sidebar" }).getByRole("listitem");
  const item = (name: string) => items.filter({ hasText: name });
  await expect(items).toHaveText([/My Tasks/, /Errands/, /Reading/]);
  const top = (await item("My Tasks").boundingBox())!;
  // Reading to the upper half of My Tasks: before it.
  await carry(page, await centre(item("Reading").getByText("Reading")), { x: top.x + 60, y: top.y + 6 });
  await expect(chip(page)).toHaveText("Reading");
  const l = (await line(page).boundingBox())!;
  expect(l.height).toBe(2);
  expect(Math.abs(l.y + 1 - (top.y - 2))).toBeLessThanOrEqual(1);
  await expect(item("Reading")).toHaveCSS("opacity", "0.25");
  await page.mouse.up();
  await expect(items).toHaveText([/Reading/, /My Tasks/, /Errands/]);
  await expect(page.getByTestId("card-title")).toHaveText(["Reading", "My Tasks", "Errands"]);
  for (const name of ["Reading", "My Tasks", "Errands"]) await expect(page.getByRole("checkbox", { name })).toBeChecked();
  // Picked up by its checkbox and dropped there: no move, and the release doesn't untick it, not even the box
  // as drawn (a click the app never hears of still flips a checkbox).
  const box = page.getByRole("checkbox", { name: "Errands" });
  await carry(page, await centre(box), await centre(box));
  await page.mouse.up();
  await expect(items).toHaveText([/Reading/, /My Tasks/, /Errands/]);
  await expect(box).toBeChecked();
  expect(await box.evaluate((el: HTMLInputElement) => el.checked)).toBe(true);
  // A plain click still unticks it. Not within 50 ms of the drop: dnd-kit drops every click until then.
  await page.waitForTimeout(100);
  await item("Errands").click();
  await expect(page.getByRole("checkbox", { name: "Errands" })).not.toBeChecked();
});
