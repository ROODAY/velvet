import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import { expect, openApp, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);

type Stubbed = { permission: NotificationPermission };
type Note = { title: string; body: string | undefined };

declare global {
  interface Window {
    __notes: { title: string; options?: NotificationOptions; onclick: (() => void) | null }[];
    __asked: number;
  }
}

/** Replaces window.Notification with a recorder (before the app loads). */
async function stubNotifications(page: Page, { permission }: Stubbed) {
  await page.addInitScript((initial) => {
    window.__notes = [];
    window.__asked = 0;
    class FakeNotification {
      static permission: NotificationPermission = initial;
      static requestPermission() {
        window.__asked++;
        FakeNotification.permission = "granted";
        return Promise.resolve("granted" as NotificationPermission);
      }
      onclick: (() => void) | null = null;
      constructor(
        public title: string,
        public options?: NotificationOptions,
      ) {
        window.__notes.push(this);
      }
      close() {}
    }
    (window as unknown as { Notification: unknown }).Notification = FakeNotification;
  }, permission);
}

const notes = (page: Page): Promise<Note[]> => page.evaluate(() => window.__notes.map((n) => ({ title: n.title, body: n.options?.body })));

/** The page's clock starts at `at` (and ticks on from there); `page.clock.runFor` jumps it forward, firing timers. */
async function startAt(page: Page, at: Date) {
  await page.clock.install({ time: at });
}

/** A round trip to the engine: when it returns, the scheduler has handled every change event sent before it. */
const settle = async (page: Page) => {
  await page.evaluate(() => window.__velvet!.call({ op: "reminders", fromMs: 0, toMs: 1, allDayMinutes: null }));
  // The re-plan that follows a change makes three more calls to the engine (reminders, prune, plan) before it arms its
  // timer; three more round trips here let it finish before the test moves the clock.
  for (let i = 0; i < 3; i++) await page.evaluate(() => window.__velvet!.call({ op: "reminders", fromMs: 0, toMs: 1, allDayMinutes: null }));
};

const MIN = 60_000;
/** Advancing the clock five minutes or more past a reminder's time makes it a late one: stop just after it. */
const JUST_AFTER = 5000;

async function addTask(page: Page, title: string, when: { At: string } | { AllDay: string } | null, list: "MyTasks" | { Named: string } = "MyTasks"): Promise<string> {
  const out = await exec(page, { AddTask: { list, parent: null, title, details: "", when, deadline: null, starred: false, repeat: null } });
  return (out as { Task: string }).Task;
}

const T0 = new Date(2026, 11, 10, 10, 0);
const at = (minutes: number) => ({ At: new Date(T0.getTime() + minutes * MIN).toISOString() });

test("timed task notifies at its time", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  await addTask(page, "Call Sam", at(10));
  await settle(page);
  await page.clock.runFor(5 * MIN);
  expect(await notes(page)).toEqual([]);
  await page.clock.runFor(5 * MIN + JUST_AFTER); // 10:10, not a minute later: that would be announced as late
  await expect.poll(() => notes(page)).toEqual([{ title: "Call Sam", body: "Today, 10:10 AM" }]);
});

test("date-only task notifies at reminder time", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  // The reminder time is the device setting: 10:00 here, not the 9:00 default.
  await page.addInitScript(() => localStorage.setItem("velvet.prefs", JSON.stringify({ reminderMinutes: 600 })));
  await startAt(page, new Date(2026, 11, 10, 8, 0));
  await openApp(page);
  await addTask(page, "Water plants", { AllDay: "2026-12-10" });
  await settle(page);
  await page.clock.runFor(90 * MIN); // 9:30
  expect(await notes(page)).toEqual([]);
  await page.clock.runFor(30 * MIN + JUST_AFTER); // just past 10:00
  await expect.poll(async () => (await notes(page)).map((n) => [n.title, n.body])).toEqual([["Water plants", "Today"]]);
});

test("completing cancels reminder", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  const done = await addTask(page, "Done early", at(10));
  await addTask(page, "Still open", at(10));
  await settle(page);
  await exec(page, { Complete: { id: done } });
  await settle(page);
  await page.clock.runFor(11 * MIN);
  await expect.poll(async () => (await notes(page)).map((n) => n.title)).toEqual(["Still open"]);
});

test("late reminder under an hour fires at once, marked late", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  await addTask(page, "Missed", at(-30));
  await addTask(page, "Long gone", at(-120));
  await expect.poll(async () => (await notes(page)).map((n) => [n.title, n.body])).toEqual([["Missed", "Late: Today, 9:30 AM"]]);
});

test("only one tab notifies, and another takes over when it closes", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  const second = await page.context().newPage();
  await stubNotifications(second, { permission: "granted" });
  await startAt(second, T0);
  await openApp(second);
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const { held = [], pending = [] } = await navigator.locks.query();
        return [...held, ...pending].filter((l) => l.name === "velvet-reminders").length;
      }),
    )
    .toBe(2);

  await addTask(page, "Once", at(10));
  await settle(page);
  await settle(second);
  // The first tab holds the lock. Advance the waiting tab first: it must stay silent, so only the lock (not the
  // shown list, which the leader fills in later) can be what keeps it quiet.
  await second.clock.runFor(11 * MIN);
  await settle(second);
  expect(await notes(second)).toEqual([]);
  await page.clock.runFor(11 * MIN);
  await expect.poll(async () => (await notes(page)).map((n) => n.title)).toEqual(["Once"]);
  await settle(page);
  await settle(second);
  expect(await notes(second)).toEqual([]);

  // The leader closes and the waiting tab schedules the next one.
  // Leave the page (WebKit keeps a closed page's locks alive, but releases them when the document unloads).
  await page.goto("about:blank");
  const other = second;
  await expect.poll(() => other.evaluate(async () => ((await navigator.locks.query()).pending ?? []).length)).toBe(0);
  await addTask(other, "Twice", at(25));
  await settle(other);
  await other.clock.runFor(15 * MIN);
  await expect.poll(async () => (await notes(other)).map((n) => n.title)).toEqual(["Twice"]);
});

test("banner requests permission", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "default" });
  await startAt(page, T0);
  await openApp(page);
  const banner = page.getByRole("button", { name: "Turn on reminders" });
  await expect(banner).toBeVisible();
  expect(await page.evaluate(() => window.__asked)).toBe(0); // never asked on load
  await banner.click();
  expect(await page.evaluate(() => window.__asked)).toBe(1);
  await expect(banner).toHaveCount(0);
  // Granted: the scheduler is on.
  await addTask(page, "After grant", at(10));
  await settle(page);
  await page.clock.runFor(11 * MIN);
  await expect.poll(async () => (await notes(page)).map((n) => n.title)).toEqual(["After grant"]);
});

test("banner can be dismissed for good, and shows even when reminders are Off", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "default" });
  await openApp(page);
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toBeVisible();
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toHaveCount(0);
  await page.reload();
  await page.getByTestId("list-card").first().waitFor();
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toHaveCount(0);
  expect(await page.evaluate(() => window.__asked)).toBe(0);

  await page.evaluate(() => localStorage.setItem("velvet.prefs", JSON.stringify({ remindersBannerDismissed: false })));
  await page.reload();
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toBeVisible();
  await page.evaluate(() => localStorage.setItem("velvet.prefs", JSON.stringify({ reminderMinutes: null })));
  await page.reload();
  await page.getByTestId("list-card").first().waitFor();
  // Off only disables date-only reminders: timed ones still need the permission, so the banner stays.
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toBeVisible();
});

test("no banner when permission is denied", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "denied" });
  await openApp(page);
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toHaveCount(0);
});

test("clicking a notification opens the task in its list, even a hidden one", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  await exec(page, { CreateList: { name: "Errands" } });
  const lists = await page.evaluate(() => window.__velvet!.call<{ key: { Named: string } | "MyTasks"; name: string }[]>({ op: "lists" }));
  const errands = lists.find((l) => l.name === "Errands")!.key;
  await addTask(page, "Buy stamps", at(10), errands);
  await page.getByRole("link", { name: "Starred" }).click();
  await expect(page).toHaveURL(/\/starred/);
  await page.evaluate((key) => {
    const hidden = [JSON.stringify(key)];
    localStorage.setItem("velvet.prefs", JSON.stringify({ hiddenLists: hidden }));
    window.dispatchEvent(new StorageEvent("storage", { key: "velvet.prefs" }));
  }, errands);
  await settle(page);
  await page.clock.runFor(11 * MIN);
  await expect.poll(async () => (await notes(page)).length).toBe(1);
  await page.evaluate(() => window.__notes[0].onclick?.());
  await expect(page).not.toHaveURL(/\/starred/);
  await expect(page.getByRole("region", { name: "Errands" })).toBeVisible();
  await expect(page.getByPlaceholder("Title")).toHaveValue("Buy stamps");
});

test("clicking a notification scrolls to a task far down a long list", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  for (let i = 0; i < 60; i++) await addTask(page, `Below ${i}`, null);
  await addTask(page, "Call Sam", at(10));
  for (let i = 0; i < 60; i++) await addTask(page, `Above ${i}`, null);
  await settle(page);
  await expect(page.getByTestId("task-title").filter({ hasText: "Call Sam" })).toHaveCount(0); // not drawn
  await page.clock.runFor(10 * MIN + JUST_AFTER);
  await expect.poll(() => notes(page)).toHaveLength(1);
  await page.evaluate(() => window.__notes[0].onclick?.());
  await expect(page.getByPlaceholder("Title")).toHaveValue("Call Sam");
  await expect(page.getByPlaceholder("Title")).toBeInViewport();
});

test("no Notification API: the app still works and nothing throws", async ({ freshPage: page }) => {
  await page.addInitScript(() => {
    delete (window as unknown as { Notification?: unknown }).Notification;
  });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await openApp(page);
  await expect(page.getByTestId("list-card").first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Turn on reminders" })).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("clicking a notification for a task that is no longer open says so", async ({ freshPage: page }) => {
  await stubNotifications(page, { permission: "granted" });
  await startAt(page, T0);
  await openApp(page);
  const id = await addTask(page, "Gone soon", at(10));
  await settle(page);
  await page.clock.runFor(10 * MIN + JUST_AFTER);
  await expect.poll(async () => (await notes(page)).length).toBe(1);
  await exec(page, { Complete: { id } });
  await page.evaluate(() => window.__notes[0].onclick?.());
  await settle(page); // the click has looked the task up and armed its open request
  await page.clock.runFor(6000); // the request times out
  await expect(page.getByTestId("snackbar")).toHaveText("Couldn't find that task");
});
