// What the page redraws and when it syncs: one change must not redraw the whole board, and opening the app syncs once.
import type { Page } from "@playwright/test";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const add = (page: Page, title: string, when: When | null = null) =>
  page.evaluate(
    ({ title, when }) =>
      window.__velvet!.call({
        op: "exec",
        command: { AddTask: { list: "MyTasks", parent: null, title, details: "", when, deadline: null, starred: false, repeat: null } },
      }),
    { title, when },
  );

const row = (page: Page, title: string) => page.getByTestId("task-row").filter({ hasText: title });

/** Remembers the props React last gave each row's element: a row drawn again gets new ones (react-dom's `__reactProps$…`). */
const rememberRows = (page: Page) =>
  page.evaluate(() => {
    const propsOf = (el: Element) => (el as unknown as Record<string, unknown>)[Object.keys(el).find((k) => k.startsWith("__reactProps$"))!];
    const seen = new Map([...document.querySelectorAll("[data-task-id]")].map((el) => [el, propsOf(el)]));
    if ([...seen.values()].some((p) => p === undefined)) throw new Error("react-dom no longer keeps props on its elements");
    Object.assign(window, { __redrawn: () => [...seen].filter(([el, props]) => propsOf(el) !== props).map(([el]) => el.querySelector("[data-testid=task-title]")!.textContent) });
  });
const redrawn = (page: Page) => page.evaluate(() => (window as unknown as { __redrawn(): string[] }).__redrawn());

test("adding a task redraws no other row but the one that was first", async ({ freshPage: page }) => {
  await openApp(page);
  for (const t of ["one", "two", "three"]) await add(page, t);
  await expect(page.getByTestId("task-row")).toHaveCount(3);
  const first = await page.getByTestId("task-title").first().textContent();
  await rememberRows(page);
  await add(page, "four");
  await expect(page.getByTestId("task-row")).toHaveCount(4);
  // The first row was the tab stop and couldn't move to the top; the new first row takes both over.
  expect((await redrawn(page)).filter((t) => t !== first)).toEqual([]);
});

test("a sync that brings nothing redraws no row", async ({ freshPage: page }) => {
  await openApp(page);
  await add(page, "one");
  await expect(row(page, "one")).toBeVisible();
  await page.evaluate(() => window.__velvet!.call({ op: "sync" }));
  await rememberRows(page);
  await page.evaluate(() => window.__velvet!.call({ op: "sync" }));
  // The status reaches the page before the answer does; two frames later React has drawn what it changed.
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  expect(await redrawn(page)).toEqual([]);
});

test("a date label changes at midnight though its task doesn't", async ({ freshPage: page }) => {
  const day = new Date("2027-03-10T15:00:00Z");
  await page.clock.setFixedTime(day);
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), day.getTime());
  await add(page, "dated", { AllDay: "2027-03-11" });
  await expect(row(page, "dated").getByTestId("chip-label")).toHaveText("Tomorrow");
  const next = day.getTime() + 24 * 3_600_000;
  await page.clock.setFixedTime(new Date(next));
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), next);
  await expect(row(page, "dated").getByTestId("chip-label")).toHaveText("Today");
});

test("opening the app syncs once", async ({ freshPage: page }) => {
  await openApp(page);
  await add(page, "kept");
  await page.evaluate(() => window.__velvet!.call({ op: "sync" }));
  // Closing the only tab ends the shared worker, so the next page starts a new one, as opening the app does.
  const again = await page.context().newPage();
  await page.close();
  await again.addInitScript(() => {
    const states: string[] = [];
    let hook: typeof window.__velvet;
    Object.defineProperty(window, "__velvet", {
      configurable: true,
      get: () => hook,
      set: (h: NonNullable<typeof window.__velvet>) => {
        hook = h;
        h.on((e) => void (e.type === "sync" && states.push(e.state.status)));
      },
    });
    Object.assign(window, { __states: states });
  });
  await openApp(again);
  await expect(row(again, "kept")).toBeVisible();
  const states = () => again.evaluate(() => (window as unknown as { __states: string[] }).__states);
  await expect.poll(states).toContain("idle");
  // Past the startup wait, and long enough for a second sync to show.
  await again.waitForTimeout(3000);
  expect((await states()).filter((s) => s === "syncing")).toHaveLength(1);
});
