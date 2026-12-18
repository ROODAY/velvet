// Rows slide into place: after a change, each row that moved slides from where it was on screen to its new place.
// These tests sample every row's top on each animation frame and check the shape of the motion (monotonic, with frames
// in between, finished within a bound with slack), not exact times.
import type { Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { ListKey } from "../src/core/generated/ListKey";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import { expect, openApp, pairedDevice, settle, test } from "./fixtures";

const exec = (page: Page, command: Command) => page.evaluate((c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }), command);
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call({ op: "sync" }));

async function addTask(page: Page, title: string, list: ListKey = "MyTasks"): Promise<string> {
  const out = await exec(page, { AddTask: { list, parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
  return (out as { Task: string }).Task;
}

/** Adds the titles so that they show in the given order (a new task goes to the top). */
async function addShown(page: Page, titles: string[], list: ListKey = "MyTasks"): Promise<Record<string, string>> {
  const ids: Record<string, string> = {};
  for (const t of [...titles].reverse()) ids[t] = await addTask(page, t, list);
  return ids;
}

const card = (page: Page, name = "My Tasks") => page.getByRole("region", { name });
const rowTitles = (scope: Locator) => scope.getByTestId("task-title");
const row = (scope: Locator, title: string) => scope.getByTestId("task-row").filter({ has: scope.page().getByTestId("task-title").filter({ hasText: new RegExp(`^${title}$`) }) });

type Frame = { t: number; order: string[]; tops: Record<string, number>; held: string[] };

/**
 * Gives the page `__ending()`: whether an animation is in its last frame (20 ms), or has ended but is still listed. In
 * a frame like that, Linux WebKit (CI's) can read a stale place for the animated element, the one from the
 * animation's first frame (a page of plain boxes does it too, in the last millisecond; on CI it came earlier too). The
 * recorders skip such a frame: it would show the slide within a pixel or so of its end.
 */
const watchEnding = (page: Page) =>
  page.evaluate(() => {
    const ending = () =>
      document.getAnimations().some((a) => {
        const { endTime, fill } = a.effect!.getComputedTiming();
        // Not one that keeps its end (`fill`): that one stays listed for good.
        if (a.playState === "finished") return fill === "none" || fill === "backwards";
        return a.playState === "running" && typeof a.currentTime === "number" && Number(endTime) - a.currentTime < 20;
      });
    Object.assign(window, { __ending: ending });
  });
type Ending = { __ending(): boolean };

/** Records each animation frame: when, the rows' titles in page order, each row's top on screen, and which rows are completed copies kept for a moment (`held`). */
async function track(page: Page) {
  await settle(page);
  await watchEnding(page);
  await page.evaluate(() => {
    const frames: Frame[] = [];
    let on = true;
    const look = () => {
      if (!on) return;
      if ((window as unknown as Ending).__ending()) return void requestAnimationFrame(look);
      const tops: Record<string, number> = {};
      const order: string[] = [];
      const held: string[] = [];
      for (const el of document.querySelectorAll<HTMLElement>("[role=list] [data-testid=task-row]")) {
        const title = el.querySelector("[data-testid=task-title]")!.textContent!;
        order.push(title);
        tops[title] = el.getBoundingClientRect().top;
        if (el.getAttribute("aria-hidden") === "true") held.push(title);
      }
      frames.push({ t: performance.now(), order, tops, held });
      requestAnimationFrame(look);
    };
    look();
    // When the last click was, on the frames' clock.
    addEventListener("click", () => Object.assign(window, { __clicked: performance.now() }), { capture: true });
    // The rows' titles each time the page's elements change, when they change (not at the next frame, which a busy
    // browser draws late): `leftAt` times a row's leaving with these.
    const changes: Change[] = [];
    const titles = () => [...document.querySelectorAll("[role=list] [data-testid=task-row] [data-testid=task-title]")].map((e) => e.textContent!);
    const observer = new MutationObserver(() => changes.push({ t: performance.now(), order: titles() }));
    observer.observe(document.body, { childList: true, subtree: true, characterData: true });
    Object.assign(window, { __frames: () => ((on = false), observer.disconnect(), frames), __changes: changes });
  });
}

type Change = { t: number; order: string[] };

/** When (on the frames' clock) the page first had no row `title` from `from` on, by the changes `track` noted. */
async function leftAt(page: Page, title: string, from = 0): Promise<number> {
  const changes = await page.evaluate(() => (window as unknown as { __changes: Change[] }).__changes);
  const c = changes.find((x) => x.t >= from && !x.order.includes(title));
  expect(c, `${title} left`).toBeDefined();
  return c!.t;
}

/**
 * How many of a slide's frames must show it in between: `n` (as at 60 frames a second), or half the frames the browser
 * surely drew during the slide of `ms` that frame `at` shows, if that is fewer (a busy browser, or WebKit on Windows,
 * draws some 30 a second). The slide began after the frame before `at`, by frame `at` at the latest: the frames after
 * `at` and within `ms` of the one before it. A browser that drew nothing for a while may have drawn none of those.
 */
function frameCount(fs: Frame[], n: number, ms: number, at = changedAt(fs)): number {
  const began = fs[at - 1]?.t ?? fs[at]!.t;
  const drawn = fs.filter((f) => f.t > fs[at]!.t && f.t < began + ms).length;
  return Math.min(n, Math.floor(drawn / 2));
}

/** Stops recording (after `ms`, so the slides started have ended) and returns the frames. */
async function frames(page: Page, ms = 700): Promise<Frame[]> {
  await page.waitForTimeout(ms);
  return page.evaluate(() => (window as unknown as { __frames(): Frame[] }).__frames());
}

/** The first frame whose rows differ from the first frame's: the frame the list shows the change. */
const changedAt = (fs: Frame[]) => fs.findIndex((f) => f.order.join("\n") !== fs[0]!.order.join("\n"));

/**
 * How `title` moved from the frame the list showed the change (`from`: its top just before; `to`: its top at the end):
 * the frames strictly in between, whether it only ever went one way, and how long from that frame until it reached `to`
 * for good: by the first frame that shows it there (`doneIn`), after the last that doesn't (`movedUntil`). The two are a
 * frame apart, or more when a busy browser drew nothing for a while.
 */
function motion(fs: Frame[], title: string, at = changedAt(fs)) {
  expect(at, "the list changed while recording").toBeGreaterThan(0);
  const from = fs[at - 1]!.tops[title]!;
  const after = fs.slice(at).filter((f) => title in f.tops);
  const to = after.at(-1)!.tops[title]!;
  const tops = after.map((f) => f.tops[title]!);
  const dir = Math.sign(to - from);
  const between = tops.filter((y) => (y - from) * dir > 0.5 && (to - y) * dir > 0.5).length;
  const monotonic = tops.every((y, i) => i === 0 || (y - tops[i - 1]!) * dir >= -0.5) && (tops[0]! - from) * dir >= -0.5;
  const done = after.findIndex((_, k) => tops.slice(k).every((y) => Math.abs(y - to) < 0.5));
  // The slide ended after the last frame that still showed it on its way (or the one before the change).
  const movedUntil = (done > 0 ? after[done - 1]! : fs[at - 1]!).t - fs[at]!.t;
  return { from, to, between, monotonic, doneIn: after[done]!.t - fs[at]!.t, movedUntil, tops };
}

/** The largest step `title` made from one frame to the next, from the first frame on. */
function largestStep(fs: Frame[], title: string): number {
  const tops = fs.filter((f) => title in f.tops).map((f) => f.tops[title]!);
  return Math.max(0, ...tops.slice(1).map((y, i) => Math.abs(y - tops[i]!)));
}

/**
 * The steps `title` made from one frame to the next that are jumps: of `limit` px or more, and more than a slide at
 * `perMs` px a millisecond (its top speed) covers between the two frames (a busy browser draws late, the slide going
 * on meanwhile). Each as "from → to px over ms".
 */
function jumps(fs: Frame[], title: string, limit: number, perMs: number): string[] {
  const at = fs.filter((f) => title in f.tops);
  return at.slice(1).flatMap((f, i) => {
    const step = Math.abs(f.tops[title]! - at[i]!.tops[title]!);
    const ms = f.t - at[i]!.t;
    return step >= Math.max(limit, perMs * ms) ? [`${at[i]!.tops[title]} → ${f.tops[title]} over ${Math.round(ms)} ms`] : [];
  });
}

/** How much faster than its average a slide is at its fastest: CSS `ease` (`MOTION.ease`) and the editor's curve. */
const EASE_PEAK = 2.3;
const EDITOR_PEAK = 2.8;

const ROW = 32; // a one-line row's height

test.beforeEach(async ({ freshPage }) => {
  await freshPage.setViewportSize({ width: 1600, height: 1000 });
});

test("added task pushes the rows below down over about 300 ms", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await expect(rowTitles(card(page))).toHaveText(["A", "B", "C"]);
  await track(page);
  await addTask(page, "New");
  const fs = await frames(page);
  for (const t of ["A", "B", "C"]) {
    const m = motion(fs, t);
    expect(m.to - m.from, t).toBeGreaterThanOrEqual(ROW - 1);
    expect(m.monotonic, `${t}: ${m.tops.join(", ")}`).toBe(true);
    expect(m.between, t).toBeGreaterThanOrEqual(frameCount(fs, 10, 300));
    expect(m.doneIn, t).toBeGreaterThan(200);
    expect(m.movedUntil, t).toBeLessThan(450);
  }
});

test("a task added to an empty list slides down into place", async ({ freshPage: page }) => {
  await openApp(page);
  await expect(card(page).getByTestId("task-row")).toHaveCount(0);
  await track(page);
  await addTask(page, "First");
  const fs = await frames(page);
  const tops = fs.filter((f) => "First" in f.tops).map((f) => f.tops.First!);
  const to = tops.at(-1)!;
  // From a row above its place. Measured from there, not from the first frame the row shows in: a busy browser draws
  // that one late, some way into the slide.
  const from = to - ROW;
  const n = frameCount(fs, 10, 300);
  expect(tops[0]! - from, tops.join(", ")).toBeGreaterThan(-1);
  // ...but no further in than the slide can have gone by then: it began after the frame before (5 ms more, as the
  // animations' clock reads each frame's start, a little before the recorder does).
  const at = changedAt(fs);
  const most = Math.min(1, (EASE_PEAK * (fs[at]!.t - fs[at - 1]!.t + 5)) / 300);
  expect(to - tops[0]!, tops.join(", ")).toBeGreaterThan(ROW * (1 - most) - 1);
  if (n > 0) expect(to - tops[0]!, tops.join(", ")).toBeGreaterThan(0.5);
  expect(tops.every((y, i) => i === 0 || y >= tops[i - 1]! - 0.5), tops.join(", ")).toBe(true);
  expect(tops.filter((y) => y > from + 0.5 && y < to - 0.5).length).toBeGreaterThanOrEqual(n);
});

test("move to top slides both rows over about 150 ms", async ({ freshPage: page }) => {
  await openApp(page);
  const ids = await addShown(page, ["A", "B", "C"]);
  await track(page);
  await exec(page, { MoveTask: { id: ids.C!, to: { list: "MyTasks", parent: null, after: null } } });
  const fs = await frames(page);
  expect(fs.at(-1)!.order).toEqual(["C", "A", "B"]);
  const up = motion(fs, "C");
  expect(up.to - up.from).toBeLessThan(-2 * ROW + 1);
  for (const [t, m] of [["C", up], ["A", motion(fs, "A")]] as const) {
    expect(m.monotonic, `${t}: ${m.tops.join(", ")}`).toBe(true);
    expect(m.between, t).toBeGreaterThanOrEqual(frameCount(fs, 4, 150));
    expect(m.doneIn, t).toBeGreaterThan(80);
    expect(m.movedUntil, t).toBeLessThan(300);
  }
});

test("move to another list closes the old gap and opens the new one", async ({ freshPage: page }) => {
  await openApp(page);
  await exec(page, { CreateList: { name: "Other" } });
  const other = await page.evaluate(() => window.__velvet!.call<{ key: ListKey; name: string }[]>({ op: "lists" }).then((ls) => ls.find((l) => l.name === "Other")!.key));
  await addShown(page, ["X", "Y"], other);
  await addShown(page, ["A", "B", "C"]);
  await expect(rowTitles(card(page, "Other"))).toHaveText(["X", "Y"]);
  const r = row(card(page), "B");
  await r.hover();
  await r.getByRole("button", { name: "Task options" }).click();
  await track(page);
  await page.getByRole("menu").getByRole("menuitemradio", { name: "Other" }).click();
  const fs = await frames(page);
  expect(fs.at(-1)!.order).toEqual(["A", "C", "B", "X", "Y"]);
  const c = motion(fs, "C");
  expect(c.to - c.from).toBeLessThan(-ROW + 1);
  expect(c.monotonic, c.tops.join(", ")).toBe(true);
  expect(c.between).toBeGreaterThanOrEqual(frameCount(fs, 4, 150));
  expect(c.movedUntil).toBeLessThan(300);
  for (const t of ["X", "Y"]) {
    const m = motion(fs, t);
    expect(m.to - m.from, t).toBeGreaterThanOrEqual(ROW - 1);
    expect(m.monotonic, `${t}: ${m.tops.join(", ")}`).toBe(true);
    expect(m.between, t).toBeGreaterThanOrEqual(frameCount(fs, 10, 300));
    expect(m.movedUntil, t).toBeLessThan(450);
  }
  // The row that stayed above doesn't move. The web's existing message is the only one.
  expect(motion(fs, "A").between).toBe(0);
  await expect(page.getByTestId("snackbar")).toHaveText(/Task moved to Other/);
});

test("a change from sync slides too", async ({ freshPage: a }) => {
  await openApp(a);
  await addShown(a, ["A", "B"]);
  await sync(a);
  const b = await pairedDevice(a);
  try {
    await addTask(b, "Remote");
    // b sends it only once a is recording: the server's push would otherwise have a fetch it earlier.
    await track(a);
    await sync(b);
    await sync(a);
    await expect(rowTitles(card(a))).toHaveText(["Remote", "A", "B"]);
    const fs = await frames(a);
    for (const t of ["A", "B"]) {
      const m = motion(fs, t);
      expect(m.to - m.from, t).toBeGreaterThanOrEqual(ROW - 1);
      expect(m.monotonic, `${t}: ${m.tops.join(", ")}`).toBe(true);
      expect(m.between, t).toBeGreaterThanOrEqual(frameCount(fs, 10, 300));
    }
  } finally {
    await b.context().close();
  }
});

test("a sync mid-slide continues from where the rows are", async ({ freshPage: a }) => {
  await openApp(a);
  await addShown(a, ["A", "B"]);
  await sync(a);
  const b = await pairedDevice(a);
  try {
    await addTask(b, "Remote");
    // Every slide here takes SLOW times as long, so the sync (a round trip for each device) surely lands while the
    // rows are still sliding from the local add, and a late frame can't make a step as big as a jump.
    const SLOW = 4;
    await a.evaluate((k) => {
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (this: Element, frames: Parameters<Element["animate"]>[0], o?: number | KeyframeAnimationOptions) {
        return animate.call(this, frames, typeof o === "object" && typeof o.duration === "number" ? { ...o, duration: o.duration * k } : o);
      };
    }, SLOW);
    await track(a);
    await addTask(a, "Local");
    await expect(rowTitles(card(a)).first()).toHaveText("Local");
    await sync(b);
    await sync(a);
    await expect(rowTitles(card(a))).toHaveCount(4);
    const fs = await frames(a, 700 * SLOW);
    const local = fs.findIndex((f) => f.order.includes("Local"));
    const remote = fs.findIndex((f) => f.order.includes("Remote"));
    expect(remote, "the sync came after the local add").toBeGreaterThan(local);
    expect(fs[remote]!.t - fs[local]!.t, "the sync landed mid-slide").toBeLessThan(300 * SLOW);
    for (const t of ["A", "B"]) {
      // Two rows' worth of slide in all, never a jump of half a row's height from one frame to the next (two slides of
      // a row, each 300 ms × SLOW, at most).
      expect(jumps(fs, t, ROW / 2, (2 * EASE_PEAK * ROW) / (300 * SLOW)), t).toEqual([]);
      const tops = fs.map((f) => f.tops[t]!);
      expect(tops.at(-1)! - tops[0]!, t).toBeGreaterThanOrEqual(2 * ROW - 1);
    }
  } finally {
    await b.context().close();
  }
});

test("reduced motion: rows jump at once", async ({ freshPage: page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openApp(page);
  await addShown(page, ["A", "B"]);
  // Nothing slides, so waiting for the slides to end doesn't wait for the rows to show.
  await expect(rowTitles(card(page))).toHaveText(["A", "B"]);
  await track(page);
  await addTask(page, "New");
  const fs = await frames(page);
  for (const t of ["A", "B"]) {
    const m = motion(fs, t);
    expect(m.to - m.from, t).toBeGreaterThanOrEqual(ROW - 1);
    expect(m.between, t).toBe(0);
    expect(m.doneIn, t).toBe(0);
  }
});

test("dropping a dragged row doesn't animate it twice", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await settle(page);
  const c = card(page);
  const s = (await row(c, "A").boundingBox())!;
  const t = (await row(c, "C").boundingBox())!;
  await page.mouse.move(s.x + 150, s.y + s.height / 2);
  await page.mouse.down();
  await page.mouse.move(s.x + 150, s.y + s.height / 2 + 8, { steps: 4 });
  await page.mouse.move(s.x + 150, t.y + t.height * 0.7, { steps: 20 });
  await expect(row(c, "C").locator("xpath=ancestor-or-self::*[@data-drop-over]")).toHaveCount(1);
  await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  await track(page);
  await page.mouse.up();
  const fs = await frames(page);
  expect(fs.at(-1)!.order).toEqual(["B", "C", "A"]);
  // From the release on, the dropped row and the rows it passed only ever get closer to their new places.
  for (const t of ["A", "B", "C"]) {
    const final = fs.at(-1)!.tops[t]!;
    const away = fs.map((f) => Math.abs(f.tops[t]! - final));
    const back = away.findIndex((d, i) => i > 0 && d > away[i - 1]! + 0.5);
    expect(back, `${t}: ${away.map((d) => d.toFixed(1)).join(", ")}`).toBe(-1);
  }
});

test("a drop whose move lands late doesn't send the rows back first", async ({ freshPage: page }) => {
  // Holds the MoveTask command on its way to the core until `__move.release()`, as a busy core would answer late.
  await page.addInitScript(() => {
    const held: (() => void)[] = [];
    let holding = false;
    for (const proto of [MessagePort.prototype, Worker.prototype] as { postMessage(m: unknown): void }[]) {
      const post = proto.postMessage;
      proto.postMessage = function (this: EventTarget, m: unknown) {
        const command = (m as { op?: string; command?: object } | undefined)?.command;
        if (holding && command && "MoveTask" in command) held.push(() => post.call(this, m));
        else post.call(this, m);
      };
    }
    Object.assign(window, {
      __move: {
        hold: () => void (holding = true),
        release: () => {
          holding = false;
          held.splice(0).forEach((send) => send());
        },
      },
    });
  });
  type W = { __move: { hold(): void; release(): void } };
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await settle(page);
  const c = card(page);
  const s = (await row(c, "A").boundingBox())!;
  const t = (await row(c, "C").boundingBox())!;
  await page.mouse.move(s.x + 150, s.y + s.height / 2);
  await page.mouse.down();
  await page.mouse.move(s.x + 150, s.y + s.height / 2 + 8, { steps: 4 });
  await page.mouse.move(s.x + 150, t.y + t.height * 0.7, { steps: 20 });
  await expect(row(c, "C").locator("xpath=ancestor-or-self::*[@data-drop-over]")).toHaveCount(1);
  await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  await page.evaluate(() => (window as unknown as W).__move.hold());
  await track(page);
  await page.mouse.up();
  // Late, but well within the second the rows are kept for it (`DROP_HOLD`): a slow runner takes most of a second more
  // to answer the move and draw it.
  await page.waitForTimeout(150);
  await page.evaluate(() => (window as unknown as W).__move.release());
  await expect(rowTitles(c)).toHaveText(["B", "C", "A"]);
  const fs = await frames(page);
  expect(fs.at(-1)!.order).toEqual(["B", "C", "A"]);
  // While the move is on its way and after it lands, each row only ever gets closer to its new place.
  for (const title of ["A", "B", "C"]) {
    const final = fs.at(-1)!.tops[title]!;
    const away = fs.map((f) => Math.abs(f.tops[title]! - final));
    const back = away.findIndex((d, i) => i > 0 && d > away[i - 1]! + 0.5);
    expect(back, `${title}: ${away.map((d) => d.toFixed(1)).join(", ")}`).toBe(-1);
  }
});

test("a drop that moves nothing slides the row back at once", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await settle(page);
  const c = card(page);
  const s = (await row(c, "A").boundingBox())!;
  await page.mouse.move(s.x + 150, s.y + s.height / 2);
  await page.mouse.down();
  await page.mouse.move(s.x + 150, s.y + s.height / 2 + 12, { steps: 6 });
  await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  await track(page);
  await page.mouse.up();
  const fs = await frames(page, 600);
  expect(fs.at(-1)!.order).toEqual(["A", "B", "C"]);
  // Back in its place well before the drop's 1 s fallback, and only ever getting closer.
  const back = fs.findIndex((f) => Math.abs(f.tops.A! - s.y) < 0.5 && fs.slice(fs.indexOf(f)).every((g) => Math.abs(g.tops.A! - s.y) < 0.5));
  expect(back, fs.map((f) => (f.tops.A! - s.y).toFixed(1)).join(", ")).toBeGreaterThanOrEqual(0);
  expect(fs[back]!.t - fs[0]!.t).toBeLessThan(500);
  const away = fs.map((f) => Math.abs(f.tops.A! - s.y));
  expect(away.findIndex((d, i) => i > 0 && d > away[i - 1]! + 0.5), away.map((d) => d.toFixed(1)).join(", ")).toBe(-1);
});

test("resize does not animate later", async ({ freshPage: page }) => {
  await openApp(page);
  const long = "A long title that wraps onto more lines when the card gets narrower, ".repeat(3).trim();
  await addShown(page, [long, "Below", "Last"]);
  await expect(rowTitles(card(page))).toHaveCount(3);
  await settle(page);
  const before = (await row(card(page), "Below").boundingBox())!.y;
  await page.setViewportSize({ width: 700, height: 1000 });
  await expect.poll(async () => (await row(card(page), "Below").boundingBox())!.y).toBeGreaterThan(before + 10);
  await page.waitForTimeout(100);
  await track(page);
  // Nothing above "Last" moves when it's completed.
  await row(card(page), "Last").getByRole("button", { name: "Mark complete" }).click();
  await expect(rowTitles(card(page))).toHaveCount(2);
  const fs = await frames(page);
  for (const t of [long, "Below"]) expect(largestStep(fs, t), t).toBe(0);
});

test("off-screen rows are not measured", async ({ freshPage: page, browserName }) => {
  // Locally only: WebKit on Windows runs the core's wasm about ten times slower than the other browsers, and the
  // import of 2,000 tasks alone takes minutes there. CI runs WebKit on Linux.
  test.skip(browserName === "webkit" && process.platform === "win32", "WebKit on Windows: the 2,000-task import takes minutes");
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1600, height: 800 });
  await openApp(page);
  const items = Array.from({ length: 2000 }, (_, i) => ({ kind: "tasks#task", id: `T${i}`, title: `Task ${i}`, status: "needsAction", updated: "2026-01-01T00:00:00.000Z" }));
  await exec(page, { ImportGoogle: { json: JSON.stringify({ kind: "tasks#taskLists", items: [{ kind: "tasks#tasks", id: "L0", title: "My Tasks", items }] }) } });
  await expect(page.getByTestId("task-row")).toHaveCount(2000, { timeout: 60_000 });
  // Scrolled to the bottom: only the last rows are within a screen of the viewport.
  await card(page).getByTestId("task-row").last().scrollIntoViewIfNeeded();
  await page.waitForTimeout(300);
  await page.evaluate(() => {
    const calls: { top: number }[] = [];
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (this: Element, ...args: Parameters<Element["animate"]>) {
      calls.push({ top: this.getBoundingClientRect().top });
      return animate.apply(this, args);
    };
    Object.assign(window, { __calls: calls });
  });
  await addTask(page, "New at the top");
  await expect(rowTitles(card(page)).first()).toHaveText("New at the top");
  await page.waitForTimeout(300);
  const calls = await page.evaluate(() => (window as unknown as { __calls: { top: number }[] }).__calls);
  const vh = 800;
  // The rows at the bottom slide (so the check below isn't empty), those further than a screen away don't.
  expect(calls.filter((c) => c.top > -vh && c.top < 2 * vh).length).toBeGreaterThan(0);
  expect(calls.filter((c) => c.top <= -vh || c.top >= 2 * vh)).toEqual([]);
});

test("opening the app reads no styles or layout of the rows in the draw that shows them", async ({ freshPage: page }) => {
  // Speed: such a read makes the browser style and lay out the whole list at once, inside that draw, before the
  // first rows can show. Nothing has moved yet, so there is nothing to measure.
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await page.addInitScript(() => {
    const early: string[] = [];
    // Set at the end of the draw that put the rows in (a mutation observer runs after the task that changed the page).
    let shown = false;
    const holdsRows = (el: unknown) => !shown && el instanceof Element && el.querySelector("[data-flip-id]") !== null;
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function (this: Element) {
      if (holdsRows(this)) early.push(`getBoundingClientRect ${this.tagName}`);
      return rect.call(this);
    };
    const style = window.getComputedStyle;
    window.getComputedStyle = (el: Element, pseudo?: string | null) => {
      if (holdsRows(el)) early.push(`getComputedStyle ${el.tagName}`);
      return style.call(window, el, pseudo);
    };
    new MutationObserver((_, o) => {
      if (!document.querySelector("[data-flip-id]")) return;
      o.disconnect();
      shown = true;
    }).observe(document, { childList: true, subtree: true });
    Object.assign(window, { __early: early });
  });
  await page.reload();
  await expect(rowTitles(card(page))).toHaveCount(3);
  expect(await page.evaluate(() => (window as unknown as { __early: string[] }).__early)).toEqual([]);
});

test("filling an empty list with 2,000 tasks slides only the rows near the screen", async ({ freshPage: page, browserName }) => {
  // Locally only: WebKit on Windows runs the core's wasm about ten times slower than the other browsers, and the
  // import of 2,000 tasks alone takes minutes there. CI runs WebKit on Linux.
  test.skip(browserName === "webkit" && process.platform === "win32", "WebKit on Windows: the 2,000-task import takes minutes");
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1600, height: 800 });
  await openApp(page);
  await expect(card(page).getByTestId("task-row")).toHaveCount(0);
  await page.evaluate(() => {
    const calls: { top: number }[] = [];
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (this: Element, ...args: Parameters<Element["animate"]>) {
      if (this.closest("[role=list]")) calls.push({ top: this.getBoundingClientRect().top });
      return animate.apply(this, args);
    };
    Object.assign(window, { __calls: calls });
  });
  const items = Array.from({ length: 2000 }, (_, i) => ({ kind: "tasks#task", id: `T${i}`, title: `Task ${i}`, status: "needsAction", updated: "2026-01-01T00:00:00.000Z" }));
  await exec(page, { ImportGoogle: { json: JSON.stringify({ kind: "tasks#taskLists", items: [{ kind: "tasks#tasks", id: "L0", title: "My Tasks", items }] }) } });
  await expect(page.getByTestId("task-row")).toHaveCount(2000, { timeout: 60_000 });
  await page.waitForTimeout(300);
  const calls = await page.evaluate(() => (window as unknown as { __calls: { top: number }[] }).__calls);
  const vh = 800;
  // The first rows slide down into the empty card; those further than a screen away don't.
  expect(calls.filter((c) => c.top > -vh && c.top < 2 * vh).length).toBeGreaterThan(0);
  expect(calls.filter((c) => c.top <= -vh || c.top >= 2 * vh)).toEqual([]);
});

test("typing goes on while the editor opens", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A"]);
  await card(page).getByRole("button", { name: "Add a task" }).click();
  await page.keyboard.type("Typed at once");
  await expect(page.getByPlaceholder("Title")).toHaveValue("Typed at once");
  await page.keyboard.press("Enter");
  await expect(rowTitles(card(page))).toHaveText(["Typed at once", "A"]);
});

test("the editor opens and closes with a 250 ms slide", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B"]);
  await track(page);
  await rowTitles(card(page)).first().click();
  await expect(page.getByTestId("task-editor")).toBeVisible();
  let fs = await frames(page);
  // While A's editor opens (in A's place: from the frame A's row is gone), B is pushed down smoothly.
  const opening = fs.slice(1).map((f) => f.tops.B!);
  const down = opening.filter((y, i) => i > 0 && y > opening[i - 1]! + 0.5).length;
  expect(down).toBeGreaterThanOrEqual(frameCount(fs, 6, 250));
  const pushed = Math.abs(fs.at(-1)!.tops.B! - fs[0]!.tops.B!);
  expect(jumps(fs, "B", ROW, (EDITOR_PEAK * pushed) / 250)).toEqual([]);
  await track(page);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("task-editor")).toHaveCount(0);
  fs = await frames(page);
  const closedAt = fs.findIndex((f) => "A" in f.tops);
  const m = motion(fs, "B", closedAt);
  expect(m.to).toBeLessThan(m.from);
  expect(m.monotonic, m.tops.join(", ")).toBe(true);
  expect(m.between).toBeGreaterThanOrEqual(frameCount(fs, 6, 250, closedAt));
  expect(m.movedUntil).toBeLessThan(400);
});

// A task completed here stays 500 ms from the click (its circle checked), then leaves and the gap closes.

const circle = (scope: Locator, title: string) => row(scope, title).getByRole("button", { name: "Mark complete" });
/** When the last click was (a hold starts at its click), on the frames' clock. */
const clickedAt = (page: Page) => page.evaluate(() => (window as unknown as { __clicked: number }).__clicked);
/** The index of the first frame from `from` on without `title`. */
const goneAt = (fs: Frame[], title: string, from = 0) => fs.findIndex((f, i) => i >= from && !f.order.includes(title));

/** Collects console errors and page errors. */
function errors(page: Page): string[] {
  const out: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error") out.push(m.text());
  });
  page.on("pageerror", (e) => out.push(e.message));
  return out;
}

test("completed row stays 500 ms then the gap closes", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await track(page);
  await circle(card(page), "B").click();
  const at = await clickedAt(page);
  const fs = await frames(page, 1000);
  const gone = goneAt(fs, "B");
  expect(gone, "B left").toBeGreaterThan(0);
  // Kept from the click for the hold (timed by the page's change, not the frame after it), and shown as checked
  // meanwhile.
  const left = (await leftAt(page, "B", at)) - at;
  expect(left).toBeGreaterThan(450);
  expect(left).toBeLessThan(650);
  // Some frames to tell by (a busy browser may draw only a few right after the click). B is shown checked from when the
  // complete lands (a busy core takes a while), and stays so.
  const during = fs.filter((f) => f.t > at + 100 && f.t < at + 450);
  expect(during.length).toBeGreaterThan(0);
  for (const f of during) expect(f.order).toEqual(["A", "B", "C"]);
  const checked = during.findIndex((f) => f.held.length > 0);
  expect(checked, "B shown checked").toBeGreaterThanOrEqual(0);
  for (const f of during.slice(checked)) expect(f.held).toEqual(["B"]);
  // ...within 250 ms of the click: the last frame not showing it came before then.
  const first = fs.indexOf(during[checked]!);
  expect(fs[first - 1]!.t - at, "B shown checked late").toBeLessThan(250);
  // Nothing moves until it leaves; then C slides up into its place over about 150 ms.
  for (const t of ["A", "C"]) expect(new Set(fs.slice(0, gone).map((f) => f.tops[t])).size, t).toBe(1);
  const c = motion(fs, "C", gone);
  expect(c.to - c.from).toBeLessThan(-ROW + 1);
  expect(c.monotonic, c.tops.join(", ")).toBe(true);
  expect(c.between).toBeGreaterThanOrEqual(frameCount(fs, 4, 150, gone));
  expect(c.movedUntil).toBeLessThan(300);
  await expect(page.getByRole("button", { name: /Completed \(1\)/ })).toBeVisible();
});

test("the Completed count changes when the row leaves", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B"]);
  await settle(page);
  await circle(card(page), "B").click();
  await expect(card(page).locator("[data-testid=task-row][aria-hidden=true]")).toHaveCount(1);
  await expect(page.getByRole("button", { name: /Completed/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Completed \(1\)/ })).toBeVisible();
  await expect(card(page).getByTestId("task-row")).toHaveCount(1);
});

test("a subtask completed before its parent stays in Completed while the parent is held", async ({ freshPage: page }) => {
  await openApp(page);
  const ids = await addShown(page, ["P", "Q"]);
  for (const title of ["Y", "X"]) await exec(page, { AddTask: { list: "MyTasks", parent: ids.P!, title, details: "", when: null, deadline: null, starred: false, repeat: null } });
  const x = (await page.evaluate(() => window.__velvet!.call<{ completed: { id: string; title: string }[]; open: { subtasks: { id: string; title: string }[] }[] }>({ op: "listView", key: "MyTasks" }))).open[0]!.subtasks.find((s) => s.title === "X")!.id;
  await exec(page, { Complete: { id: x } });
  await expect(page.getByRole("button", { name: "Completed (1)" })).toBeVisible();
  await settle(page);
  // Each frame: whether a copy shows, and the Completed button's text.
  await page.evaluate(() => {
    const seen: { copy: boolean; completed: string | null }[] = [];
    let on = true;
    const look = () => {
      if (!on) return;
      const copy = document.querySelector("[data-testid=task-row][aria-hidden=true]") !== null;
      const button = [...document.querySelectorAll("[aria-expanded]")].map((b) => /Completed \(\d+\)/.exec(b.textContent!)?.[0]).find(Boolean);
      seen.push({ copy, completed: button ?? null });
      requestAnimationFrame(look);
    };
    look();
    Object.assign(window, { __seen: () => ((on = false), seen) });
  });
  await circle(card(page), "P").click();
  await expect(rowTitles(card(page))).toHaveText(["Q"]);
  await page.waitForTimeout(100);
  const seen = await page.evaluate(() => (window as unknown as { __seen(): { copy: boolean; completed: string | null }[] }).__seen());
  const held = seen.filter((f) => f.copy);
  expect(held.length).toBeGreaterThan(0);
  // X was done before: only the copy's own rows wait for it to leave.
  for (const f of held) expect(f.completed).toBe("Completed (1)");
});

test("a held copy is drawn with style rules the page already has", async ({ freshPage: page }) => {
  // Speed: a rule added when the first copy is drawn makes the browser restyle every row (25 ms on 2,000).
  await openApp(page);
  await addShown(page, ["A", "B"]);
  await settle(page);
  // The generated classes (one per set of rules) used in and under `el`, but for the click's ripple (as before).
  const classes = (el: Locator) =>
    el.evaluate((root) => [
      ...new Set(
        [root, ...root.querySelectorAll("*")]
          .filter((e) => !e.closest(".MuiTouchRipple-root"))
          .flatMap((e) => [...e.classList])
          .filter((c) => c.startsWith("css-")),
      ),
    ]);
  const before = await classes(page.locator("body"));
  await circle(card(page), "B").click();
  const copy = card(page).locator("[data-testid=task-row][aria-hidden=true]");
  await expect(copy).toHaveCount(1);
  expect((await classes(copy)).filter((c) => !before.includes(c))).toEqual([]);
  // Its look still holds: it takes no clicks, and its check grows into the circle.
  expect(await copy.evaluate((el) => getComputedStyle(el).pointerEvents)).toBe("none");
  const check = await copy.locator("button > span").first().evaluate((el) => {
    const name = getComputedStyle(el).animationName;
    const defined = [...document.styleSheets].some((sheet) => [...sheet.cssRules].some((r) => r instanceof CSSKeyframesRule && r.name === name));
    return { name, defined };
  });
  expect(check).toEqual({ name: "velvet-check-in", defined: true });
});

test("rapid completes: each click lands on the row that was under it", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C", "D"]);
  await settle(page);
  const boxes = [];
  for (const t of ["A", "B", "C"]) boxes.push((await circle(card(page), t).boundingBox())!);
  for (const b of boxes) {
    await page.mouse.click(b.x + b.width / 2, b.y + b.height / 2);
    await page.waitForTimeout(100);
  }
  await expect(rowTitles(card(page))).toHaveText(["D"]);
  await expect(page.getByRole("button", { name: /Completed \(3\)/ })).toBeVisible();
});

test("rapid completes in one date group keep one heading, above the group's first row", async ({ freshPage: page }) => {
  await openApp(page);
  const pad = (n: number) => String(n).padStart(2, "0");
  const d = new Date();
  const today = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  for (const title of ["D", "C", "B", "A"])
    await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: { AllDay: today }, deadline: null, starred: false, repeat: null } });
  await exec(page, { SetListSort: { list: "MyTasks", sort: "Date" } });
  const c = card(page);
  await expect(rowTitles(c)).toHaveText(["A", "B", "C", "D"]);
  await expect(c.getByTestId("date-heading")).toHaveText(["Today"]);
  await settle(page);
  const boxes = [];
  for (const t of ["A", "B"]) boxes.push((await circle(c, t).boundingBox())!);
  // Each frame: the card's headings and whether each sits above the first row after it.
  await watchEnding(page);
  await page.evaluate(() => {
    const seen: { headings: string[]; above: boolean[]; held: number }[] = [];
    let on = true;
    const look = () => {
      if (!on) return;
      if ((window as unknown as Ending).__ending()) return void requestAnimationFrame(look);
      // The board shows this one list.
      const hs = [...document.querySelectorAll<HTMLElement>("[data-testid=date-heading]")];
      const rows = [...document.querySelectorAll<HTMLElement>("[role=list] [data-testid=task-row]")];
      const firstTop = rows.length ? rows[0]!.getBoundingClientRect().top : Infinity;
      const held = rows.filter((r) => r.getAttribute("aria-hidden") === "true").length;
      seen.push({ headings: hs.map((h) => h.textContent!), above: hs.map((h) => h.getBoundingClientRect().bottom <= firstTop + 0.5), held });
      requestAnimationFrame(look);
    };
    look();
    Object.assign(window, { __headings: () => ((on = false), seen) });
  });
  // B is clicked while A's copy is still held (A's row hasn't moved, so B is still under its box).
  for (const b of boxes) {
    await page.mouse.click(b.x + b.width / 2, b.y + b.height / 2);
    await page.waitForTimeout(100);
  }
  await expect(rowTitles(c)).toHaveText(["C", "D"]);
  await page.waitForTimeout(300);
  const seen = await page.evaluate(() => (window as unknown as { __headings(): { headings: string[]; above: boolean[]; held: number }[] }).__headings());
  expect(seen.length).toBeGreaterThan(10);
  for (const f of seen) {
    expect(f.headings, JSON.stringify(f)).toEqual(["Today"]);
    expect(f.above, JSON.stringify(f)).toEqual([true]);
  }
  // Both copies were on screen together, then one: the frames covered both steps.
  expect(seen.some((f) => f.held === 2)).toBe(true);
  expect(seen.findIndex((f) => f.held === 1 && seen.slice(0, seen.indexOf(f)).some((g) => g.held === 2))).toBeGreaterThan(0);
});

test("undo during hold brings the row back without a slide", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await track(page);
  await circle(card(page), "B").click();
  // Undone (Ctrl+Z, as the snackbar's button does) on the frame the copy shows, well within the hold.
  await page.waitForFunction(() => document.querySelector("[data-testid=task-row][aria-hidden=true]") !== null, null, { polling: "raf" });
  await page.keyboard.press("Control+z");
  await expect(circle(card(page), "B")).toBeVisible();
  const fs = await frames(page, 900);
  // B never leaves (the undo landed within the hold), and once it is back as itself it stays so.
  for (const f of fs) expect(f.order).toEqual(["A", "B", "C"]);
  const copy = fs.findIndex((f) => f.held.length > 0);
  const back = fs.findIndex((f, i) => i > copy && f.held.length === 0);
  expect(copy).toBeGreaterThanOrEqual(0);
  expect(back).toBeGreaterThan(copy);
  expect(fs.slice(back).every((f) => f.held.length === 0)).toBe(true);
  for (const t of ["A", "B", "C"]) expect(largestStep(fs, t), t).toBe(0);
});

test("held task deleted by sync", async ({ freshPage: a }) => {
  const errs = errors(a);
  await openApp(a);
  const ids = await addShown(a, ["A", "B", "C"]);
  await sync(a);
  const b = await pairedDevice(a);
  try {
    // b sends the delete only after the click: the server's push would otherwise have a fetch it first.
    await exec(b, { DeleteTask: { id: ids.B! } });
    await track(a);
    await circle(card(a), "B").click();
    const at = await clickedAt(a);
    await sync(b);
    await sync(a);
    const fs = await frames(a, 1000);
    for (const f of fs) expect(f.order.filter((t) => t === "B").length).toBeLessThanOrEqual(1);
    const left = (await leftAt(a, "B", at)) - at;
    expect(left).toBeGreaterThan(450);
    expect(left).toBeLessThan(650);
    expect(fs.at(-1)!.order).toEqual(["A", "C"]);
    expect(errs).toEqual([]);
  } finally {
    await b.context().close();
  }
});

test("a starred task is held on Starred and in its list", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "S", "C"]);
  await row(card(page), "S").getByRole("button", { name: "Star task" }).click();
  const nav = page.getByRole("navigation", { name: "Sidebar" });
  await nav.getByRole("link", { name: "Starred" }).click();
  const starred = card(page, "Starred");
  await expect(rowTitles(starred)).toHaveText(["S"]);
  await track(page);
  // Kept on Starred: on the frame its copy shows, the page switches to All tasks (so it does within the hold)...
  await page.evaluate(() => {
    const look = () => {
      if (!document.querySelector("[data-testid=task-row][aria-hidden=true]")) return void requestAnimationFrame(look);
      const link = [...document.querySelectorAll<HTMLAnchorElement>("nav[aria-label=Sidebar] a")].find((a) => a.textContent!.includes("All tasks"))!;
      link.click();
    };
    look();
  });
  await circle(starred, "S").click();
  const at = await clickedAt(page);
  // ...and it is kept in its own list too.
  await expect(rowTitles(card(page))).toHaveText(["A", "S", "C"]);
  const fs = await frames(page, 1000);
  const mine = fs.filter((f) => f.order.includes("A"));
  expect(mine.length).toBeGreaterThan(0);
  const left = (await leftAt(page, "S", mine[0]!.t)) - at;
  expect(left).toBeGreaterThan(450);
  expect(left).toBeLessThan(650);
  for (const f of mine.filter((f) => f.order.includes("S"))) expect(f.held).toEqual(["S"]);
  expect(fs.at(-1)!.order).toEqual(["A", "C"]);
});

test("repeating task: next occurrence appears only after the hold, where the date sort puts it", async ({ freshPage: page }) => {
  // A fixed time and zone (the e2e-only `testNow` and `testTz`, as in behaviour.spec.ts), so it doesn't depend on the
  // time of day: 2027-06-14 12:00 UTC.
  const instant = Date.UTC(2027, 5, 14, 12, 0);
  await page.clock.setFixedTime(new Date(instant));
  await openApp(page);
  await page.evaluate((ms) => window.__velvet!.call({ op: "testNow", ms }), instant);
  await page.evaluate(() => window.__velvet!.call({ op: "testTz", tz: "UTC" }));
  // Daily at 23:59, last due yesterday: the next occurrence is today at 23:59, so it shows in the list at once.
  const daily: RepeatRule = { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" };
  await exec(page, { AddTask: { list: "MyTasks", parent: null, title: "Rep", details: "", when: { At: "2027-06-13T23:59:00Z" }, deadline: null, starred: false, repeat: daily } });
  for (const [title, day] of [["Now", "2027-06-14"], ["Later", "2027-06-17"]] as const)
    await exec(page, { AddTask: { list: "MyTasks", parent: null, title, details: "", when: { AllDay: day }, deadline: null, starred: false, repeat: null } });
  await exec(page, { SetListSort: { list: "MyTasks", sort: "Date" } });
  await expect(rowTitles(card(page))).toHaveText(["Rep", "Now", "Later"]);
  await track(page);
  await circle(card(page), "Rep").click();
  const at = await clickedAt(page);
  const fs = await frames(page, 1200);
  // From the click until the copy leaves, the only "Rep" is the copy; the next occurrence shows after that.
  const first = fs.findIndex((f) => f.held.includes("Rep"));
  const last = fs.findLastIndex((f) => f.held.includes("Rep"));
  expect(first).toBeGreaterThan(0);
  for (const f of fs.slice(first, last + 1)) {
    expect(f.order.filter((t) => t === "Rep").length).toBe(1);
    expect(f.held).toEqual(["Rep"]);
  }
  expect(fs[last + 1]!.t - at).toBeGreaterThan(450);
  const shows = fs.findIndex((f, i) => i > last && f.order.includes("Rep"));
  expect(shows, JSON.stringify(fs.at(-1))).toBeGreaterThan(last);
  // Where the core's date sort puts it.
  const view = await page.evaluate(() => window.__velvet!.call<{ open: { task: { title: string } }[] }[]>({ op: "allTasks", keys: ["MyTasks"] }));
  expect(fs.at(-1)!.order).toEqual(view[0]!.open.map((n) => n.task.title));
  expect(fs.at(-1)!.held).toEqual([]);
  await page.evaluate(() => window.__velvet!.call({ op: "testTz", tz: null }));
  await page.evaluate(() => window.__velvet!.call({ op: "testNow", ms: null }));
});

test("completed by sync closes at once", async ({ freshPage: a }) => {
  await openApp(a);
  const ids = await addShown(a, ["A", "B", "C"]);
  await sync(a);
  const b = await pairedDevice(a);
  try {
    // b sends it only once a is recording: the server's push would otherwise have a fetch it earlier.
    await exec(b, { Complete: { id: ids.B! } });
    await track(a);
    await sync(b);
    await sync(a);
    await expect(rowTitles(card(a))).toHaveText(["A", "C"]);
    const fs = await frames(a);
    expect(fs.every((f) => f.held.length === 0)).toBe(true);
    const c = motion(fs, "C", goneAt(fs, "B"));
    expect(c.to - c.from).toBeLessThan(-ROW + 1);
    expect(c.between).toBeGreaterThanOrEqual(frameCount(fs, 4, 150, goneAt(fs, "B")));
    expect(c.movedUntil).toBeLessThan(300);
  } finally {
    await b.context().close();
  }
});

test("reduced motion: no hold", async ({ freshPage: page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  // Nothing slides, so waiting for the slides to end doesn't wait for the rows to show.
  await expect(rowTitles(card(page))).toHaveText(["A", "B", "C"]);
  await track(page);
  await circle(card(page), "B").click();
  const at = await clickedAt(page);
  await expect(rowTitles(card(page))).toHaveText(["A", "C"]);
  const fs = await frames(page);
  expect(fs.every((f) => f.held.length === 0)).toBe(true);
  expect((await leftAt(page, "B", at)) - at).toBeLessThan(300);
});

test("completing with Space moves focus to the next row as before; the copy takes no focus", async ({ freshPage: page }) => {
  await openApp(page);
  const ids = await addShown(page, ["A", "B", "C"]);
  await settle(page);
  await row(card(page), "B").focus();
  await page.keyboard.press(" ");
  await expect(card(page).locator("[data-testid=task-row][aria-hidden=true]")).toHaveCount(1);
  const focused = () => page.evaluate(() => document.activeElement?.getAttribute("data-task-id") ?? null);
  expect(await focused()).toBe(ids.C);
  // Up from C skips the copy.
  await page.keyboard.press("ArrowUp");
  expect(await focused()).toBe(ids.A);
  expect(await page.evaluate(() => document.querySelector("[data-testid=task-row][aria-hidden=true]")!.hasAttribute("inert"))).toBe(true);
  await expect(card(page).getByTestId("task-row")).toHaveCount(2);
  expect(await focused()).toBe(ids.A);
});

// What follows the rows (the Completed section and the card's end) slides with them, never drawn over them.

type EndFrame = { t: number; last: number; done: { top: number; bottom: number } | null; cardBottom: number };

/** Records each frame of My Tasks: the bottom of its last row as drawn, the Completed button's top and bottom, and the card's bottom. */
async function trackEnd(page: Page) {
  await settle(page);
  await watchEnding(page);
  await page.evaluate(() => {
    const frames: EndFrame[] = [];
    let on = true;
    const look = () => {
      if (!on) return;
      if ((window as unknown as Ending).__ending()) return void requestAnimationFrame(look);
      const card = document.querySelector<HTMLElement>('section[aria-label="My Tasks"]')!;
      const rows = card.querySelectorAll("[role=list] [data-testid=task-row]");
      const button = [...card.querySelectorAll("button[aria-expanded]")].find((b) => b.textContent!.includes("Completed ("));
      const b = button?.getBoundingClientRect();
      frames.push({
        t: performance.now(),
        last: rows[rows.length - 1]!.getBoundingClientRect().bottom,
        done: b ? { top: b.top, bottom: b.bottom } : null,
        cardBottom: card.getBoundingClientRect().bottom,
      });
      requestAnimationFrame(look);
    };
    look();
    Object.assign(window, { __endFrames: () => ((on = false), frames) });
  });
}

async function endFrames(page: Page, ms: number): Promise<EndFrame[]> {
  await page.waitForTimeout(ms);
  return page.evaluate(() => (window as unknown as { __endFrames(): EndFrame[] }).__endFrames());
}

/**
 * `y` goes from its value in the first frame to its value in the last through at least 2 places in between (a slide,
 * not a jump), or fewer if the browser surely drew fewer than 4 frames in the 150 ms (the shortest slide) after it
 * began moving (as `frameCount`).
 */
function expectGradual(fs: EndFrame[], y: (f: EndFrame) => number, what: string) {
  const ys = fs.map(y);
  const from = ys[0]!;
  const to = ys.at(-1)!;
  expect(Math.abs(to - from), `${what}: ${ys.join(", ")}`).toBeGreaterThan(ROW - 3);
  const at = ys.findIndex((v) => Math.abs(v - from) > 0.5);
  const drawn = fs.filter((f) => f.t > fs[at]!.t && f.t < fs[at - 1]!.t + 150).length;
  const n = Math.min(2, Math.floor(drawn / 2));
  expect(new Set(ys.filter((v) => Math.abs(v - from) > 0.5 && Math.abs(v - to) > 0.5)).size, `${what}: ${ys.join(", ")}`).toBeGreaterThanOrEqual(n);
}

/** In every frame the Completed button is below the last row and inside the card; it and the card's end slide. */
function expectFollows(fs: EndFrame[]) {
  for (const [i, f] of fs.entries()) {
    expect(f.done, `Completed at frame ${i}`).not.toBeNull();
    expect(f.done!.top, `Completed over the last row at frame ${i}`).toBeGreaterThanOrEqual(f.last - 0.5);
    expect(f.cardBottom, `the card's end cuts through Completed at frame ${i}`).toBeGreaterThanOrEqual(f.done!.bottom - 0.5);
  }
  expectGradual(fs, (f) => f.done!.top, "Completed");
  expectGradual(fs, (f) => f.cardBottom, "the card's end");
}

/** My Tasks with `open` (in that order) and four completed tasks. */
async function withCompleted(page: Page, open: string[]) {
  await openApp(page);
  const done = await addShown(page, ["D1", "D2", "D3", "D4"]);
  for (const id of Object.values(done)) await exec(page, { Complete: { id } });
  await addShown(page, open);
  await expect(rowTitles(card(page))).toHaveText(open);
  await expect(page.getByRole("button", { name: /Completed \(4\)/ })).toBeVisible();
}

test("after a complete, Completed and the card's end slide up with the rows", async ({ freshPage: page }) => {
  await withCompleted(page, ["A", "B", "C"]);
  await trackEnd(page);
  await circle(card(page), "B").click();
  expectFollows(await endFrames(page, 1100));
  await expect(page.getByRole("button", { name: /Completed \(5\)/ })).toBeVisible();
});

test("the first complete: Completed shows below the rows and inside the card", async ({ freshPage: page }) => {
  await openApp(page);
  await addShown(page, ["A", "B", "C"]);
  await expect(rowTitles(card(page))).toHaveText(["A", "B", "C"]);
  await trackEnd(page);
  await circle(card(page), "B").click();
  const fs = await endFrames(page, 1100);
  for (const [i, f] of fs.entries()) {
    expect(f.cardBottom, `the card's end over the last row at frame ${i}`).toBeGreaterThanOrEqual(f.last - 0.5);
    if (!f.done) continue;
    expect(f.done.top, `Completed over the last row at frame ${i}`).toBeGreaterThanOrEqual(f.last - 0.5);
    expect(f.cardBottom, `the card's end cuts through Completed at frame ${i}`).toBeGreaterThanOrEqual(f.done.bottom - 0.5);
  }
  expect(fs.at(-1)!.done).not.toBeNull();
  // Completed comes in where the rows' end was and slides up with them.
  expectGradual(fs.filter((f) => f.done), (f) => f.done!.top, "Completed");
});

test("after an add, Completed and the card's end slide down with the rows", async ({ freshPage: page }) => {
  await withCompleted(page, ["A", "B", "C"]);
  await trackEnd(page);
  await addTask(page, "New");
  expectFollows(await endFrames(page, 700));
});

test("reduced motion: Completed jumps", async ({ freshPage: page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await withCompleted(page, ["A", "B", "C"]);
  await trackEnd(page);
  await circle(card(page), "B").click();
  await expect(page.getByRole("button", { name: /Completed \(5\)/ })).toBeVisible();
  const tops = (await endFrames(page, 300)).map((f) => f.done!.top);
  expect(new Set(tops).size, tops.join(", ")).toBe(2);
});
