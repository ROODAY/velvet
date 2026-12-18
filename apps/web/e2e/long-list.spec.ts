// A long list draws only the rows near the screen (`VirtualRows`). What must not show: the list scrolls, takes keys and
// drags, and prints as if every row were there.
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { ListView } from "../src/core/generated/ListView";
import { expect, openApp, settle, test } from "./fixtures";

const N = 300;
/** Makes a title wrap: its row is taller than the list takes it for until it is drawn. */
const LONG = "and more ".repeat(30).trim();
const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
const card = (page: Page) => page.getByRole("region", { name: "My Tasks" });
const row = (page: Page, title: string) => card(page).getByTestId("task-row").filter({ has: page.getByTestId("task-title").filter({ hasText: new RegExp(`^${title}( and more.*)?$`) }) });
const scrollTop = (page: Page) => page.evaluate(() => document.querySelector("main")!.scrollTop);
const order = (page: Page) => page.evaluate(() => window.__velvet!.call<ListView>({ op: "listView", key: "MyTasks" })).then((v) => v.open.map((n) => n.task.title));

/** "Task 0" to "Task 299", every fifth with details and every seventh with a title that wraps, and `done` completed ones. */
async function fill(page: Page, done = 0) {
  await page.setViewportSize({ width: 1200, height: 800 });
  await openApp(page);
  const at = (i: number) => new Date(Date.UTC(2026, 0, 1) - i * 60_000).toISOString();
  const task = (i: number, extra: object) => ({ kind: "tasks#task", id: `T${i}`, position: String(i).padStart(20, "0"), created: at(i), updated: at(i), ...extra });
  const items = [
    ...Array.from({ length: N }, (_, i) => task(i, { title: i % 7 === 3 ? `Task ${i} ${LONG}` : `Task ${i}`, status: "needsAction", ...(i % 5 === 0 && { notes: "One line\nand another" }) })),
    ...Array.from({ length: done }, (_, i) => task(N + i, { title: `Done ${i}`, status: "completed", completed: at(i) })),
  ];
  await exec(page, { ImportGoogle: { json: JSON.stringify({ kind: "tasks#taskLists", items: [{ kind: "tasks#tasks", id: "L0", title: "My Tasks", items }] }) } });
  await expect(page.getByRole("list", { name: `My Tasks, ${N} tasks` })).toBeVisible({ timeout: 30_000 });
  expect((await order(page))[0]).toBe("Task 0");
  await settle(page);
}

test("only the rows near the screen are drawn, and scrolling brings the others", async ({ freshPage: page }) => {
  await fill(page);
  const drawn = () => card(page).getByTestId("task-row").count();
  expect(await drawn()).toBeLessThan(80);
  await expect(row(page, "Task 150")).toHaveCount(0);
  await page.mouse.move(600, 400);
  for (let y = 0; y < 4; y++) await page.mouse.wheel(0, 1200);
  await expect.poll(() => scrollTop(page)).toBeGreaterThan(3000);
  // Wherever it stops, rows fill the screen.
  const gap = () =>
    page.evaluate(() => {
      const rows = [...document.querySelectorAll("[data-testid=task-row]")].map((r) => r.getBoundingClientRect()).filter((r) => r.bottom > 80 && r.top < 780);
      const gaps = rows.slice(1).map((r, i) => r.top - rows[i]!.bottom);
      return Math.max(rows[0]!.top - 80, 780 - rows.at(-1)!.bottom, ...gaps);
    });
  await expect.poll(gap).toBeLessThan(2);
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 1e6));
  await expect(row(page, `Task ${N - 1}`)).toBeInViewport();
  await expect(row(page, `Task ${N - 10}`)).toBeInViewport();
  expect(await drawn()).toBeLessThan(80);
});

test("opening the app never draws the whole list", async ({ freshPage: page }) => {
  await fill(page);
  await page.addInitScript(() => {
    const w = window as unknown as { __most: number };
    w.__most = 0;
    new MutationObserver(() => (w.__most = Math.max(w.__most, document.querySelectorAll("[data-testid=task-row]").length))).observe(document, { childList: true, subtree: true });
  });
  await page.reload();
  await expect(row(page, "Task 0")).toBeInViewport();
  await settle(page);
  const most = await page.evaluate(() => (window as unknown as { __most: number }).__most);
  expect(most).toBeGreaterThan(10);
  expect(most).toBeLessThan(80);
});

test("the keys reach rows that weren't drawn", async ({ freshPage: page }) => {
  await fill(page);
  await row(page, "Task 0").focus();
  await page.keyboard.press("End");
  await expect(row(page, `Task ${N - 1}`)).toBeFocused();
  await expect(row(page, `Task ${N - 1}`)).toBeInViewport();
  for (let i = 2; i <= 40; i++) await page.keyboard.press("ArrowUp");
  await expect(row(page, `Task ${N - 40}`)).toBeFocused();
  await expect(row(page, `Task ${N - 40}`)).toBeInViewport();
  // Scrolled away from, the row keeps the focus, and the keys go on from there.
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 0));
  await expect(row(page, "Task 1")).toBeInViewport();
  await expect(row(page, `Task ${N - 40}`)).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(row(page, `Task ${N - 41}`)).toBeFocused();
  await expect(row(page, `Task ${N - 41}`)).toBeInViewport();
  await page.keyboard.press("Home");
  await expect(row(page, "Task 0")).toBeFocused();
});

test("an editor scrolled away keeps what was typed", async ({ freshPage: page }) => {
  await fill(page);
  await row(page, "Task 3").click();
  await page.getByPlaceholder("Title").fill("Half typed");
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 1e6));
  await expect(row(page, `Task ${N - 1}`)).toBeInViewport();
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 0));
  await expect(page.getByPlaceholder("Title")).toHaveValue("Half typed");
  await expect(page.getByPlaceholder("Title")).toBeInViewport();
});

test("a task dragged far past the rows drawn at first lands where it is dropped", async ({ freshPage: page }) => {
  await fill(page);
  const s = (await row(page, "Task 1").boundingBox())!;
  await page.mouse.move(s.x + 150, s.y + s.height / 2);
  await page.mouse.down();
  await page.mouse.move(s.x + 150, s.y + s.height / 2 + 8, { steps: 4 });
  // Held at the bottom edge, the board scrolls.
  await page.mouse.move(s.x + 150, 790, { steps: 10 });
  let nudge = 0;
  await expect
    .poll(async () => (await page.mouse.move(s.x + 150, 790 - (++nudge % 2)), scrollTop(page)), { timeout: 20_000 })
    .toBeGreaterThan(2500);
  await page.mouse.move(s.x + 150, 400, { steps: 10 });
  await expect(row(page, "Task 1")).toBeInViewport();
  const over = card(page).locator("[data-drop-over] [data-testid=task-title]");
  await expect(over).toHaveCount(1);
  await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  const title = (await over.textContent())!;
  await page.mouse.up();
  await expect.poll(async () => (await order(page)).indexOf("Task 1")).toBeGreaterThan(45);
  const now = await order(page);
  expect(now).toHaveLength(N);
  // Dragged down onto a row, it takes that row's place: right after it.
  expect(now[now.indexOf("Task 1") - 1]).toBe(title);
  // What is on screen agrees with the core's order.
  await settle(page);
  const shown = await page.evaluate(() => [...document.querySelectorAll("[data-testid=task-row]")].filter((r) => r.getBoundingClientRect().bottom > 80 && r.getBoundingClientRect().top < 800).map((r) => r.querySelector("[data-testid=task-title]")!.textContent!));
  expect(shown).toContain("Task 1");
  const from = now.indexOf(shown[0]!);
  expect(shown).toEqual(now.slice(from, from + shown.length));
});

test("a long Completed section opens where the board is scrolled to", async ({ freshPage: page }) => {
  await fill(page, 200);
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 1e6));
  const section = card(page).getByRole("button", { name: "Completed (200)" });
  await expect(section).toBeInViewport();
  const before = await scrollTop(page);
  expect(before).toBeGreaterThan(3000);
  await section.click();
  await expect(row(page, "Done 0")).toBeInViewport();
  expect(Math.abs((await scrollTop(page)) - before)).toBeLessThan(5);
  expect(await page.getByRole("list", { name: "Completed tasks" }).getByTestId("task-row").count()).toBeLessThan(80);
  await page.evaluate(() => document.querySelector("main")!.scrollTo(0, 1e6));
  await expect(row(page, "Done 199")).toBeInViewport();
});

test("printing draws every row", async ({ freshPage: page }) => {
  await fill(page);
  const count = (event: string) =>
    page.evaluate((e) => {
      window.dispatchEvent(new Event(e));
      return document.querySelectorAll("[data-testid=task-row]").length;
    }, event);
  expect(await count("beforeprint")).toBe(N);
  await count("afterprint");
  await expect.poll(() => card(page).getByTestId("task-row").count()).toBeLessThan(80);
});
