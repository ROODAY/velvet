/**
 * Marketing screenshots for the README and the website: the web app filled with a synthetic demo set, in light and
 * dark, saved to `docs/images/` at the repository root. Not part of the e2e suite (its own config). From `apps/web`,
 * with the wasm build tools on PATH as for any e2e run:
 *
 *   npm run capture
 *
 * It starts a sync server on 127.0.0.1:8099 when none answers there and syncs once, so the top bar shows the normal
 * "Synced" state. Only the made-up tasks below ever appear. Look at every image before committing it.
 */
import path from "node:path";
import type { Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { CommandOutput } from "../src/core/generated/CommandOutput";
import type { RepeatRule } from "../src/core/generated/RepeatRule";
import type { When } from "../src/core/generated/When";
import { expect, openApp, test } from "./fixtures";

const OUT = path.resolve(import.meta.dirname, "../../../docs/images");
/** Tuesday 2026-12-08, 08:30 UTC (the capture runs in UTC). */
const NOW = new Date(Date.UTC(2026, 11, 8, 8, 30));
const THEMES = ["light", "dark"] as const;

const exec = (page: Page, command: Command) =>
  page.evaluate(
    (c) => window.__velvet!.call<CommandOutput>({ op: "exec", command: c }),
    command
  );

type Extra = {
  parent?: string;
  details?: string;
  when?: When;
  deadline?: string;
  starred?: boolean;
  repeat?: RepeatRule;
  list?: string;
  priority?: "H" | "M" | "L";
  tags?: string[];
};

async function add(
  page: Page,
  title: string,
  extra: Extra = {}
): Promise<string> {
  const out = await exec(page, {
    AddTask: {
      list: extra.list ? { Named: extra.list } : "MyTasks",
      parent: extra.parent ?? null,
      title,
      details: extra.details ?? "",
      when: extra.when ?? null,
      deadline: extra.deadline ?? null,
      starred: extra.starred ?? false,
      repeat: extra.repeat ?? null,
      priority: extra.priority,
      tags: extra.tags,
    },
  });
  return (out as { Task: string }).Task;
}

const daily: RepeatRule = {
  freq: "Daily",
  interval: 1,
  weekdays: [],
  monthly: null,
  end: "Never",
};
const weekly = (day: RepeatRule["weekdays"][number]): RepeatRule => ({
  ...daily,
  freq: "Weekly",
  weekdays: [day],
});

/** Added in reverse: the newest task is at the top of a list in "My order". */
async function seed(page: Page) {
  await exec(page, { CreateList: { name: "Work" } });
  await exec(page, { CreateList: { name: "Groceries" } });

  const done = await add(page, "Send the invoices");
  await add(page, "Weekly review", {
    when: { At: "2026-12-13T17:00:00Z" },
    repeat: weekly("Sun"),
  });
  const trip = await add(page, "Plan the trip to Lisbon", {
    details: "Flights, a place to stay, a day in Sintra",
  });
  await add(page, "Find a place to stay", {
    parent: trip,
    when: { AllDay: "2026-12-09" },
  });
  await add(page, "Book flights", {
    parent: trip,
    deadline: "2026-12-11",
    priority: "M",
  });
  await add(page, "Renew passport", {
    when: { AllDay: "2026-12-10" },
    deadline: "2026-12-18",
    priority: "H",
    tags: ["errand"],
  });
  await add(page, "Water the plants", {
    when: { AllDay: "2026-12-08" },
    repeat: daily,
  });
  await add(page, "Call the plumber", {
    when: { At: "2026-12-08T14:00:00Z" },
    starred: true,
    tags: ["phone"],
  });
  await exec(page, { Complete: { id: done } });

  await add(page, "1:1 with Sam", {
    list: "Work",
    when: { At: "2026-12-10T15:00:00Z" },
    repeat: weekly("Thu"),
  });
  await add(page, "Review the design doc", {
    list: "Work",
    details: "Leave comments by Wednesday",
    when: { AllDay: "2026-12-09" },
  });
  await add(page, "Prepare the quarterly report", {
    list: "Work",
    deadline: "2026-12-11",
    starred: true,
    priority: "H",
  });

  await add(page, "Bread", { list: "Groceries" });
  await add(page, "Lemons", { list: "Groceries" });
  await add(page, "Coffee beans", { list: "Groceries", starred: true });
  await add(page, "Oat milk", { list: "Groceries" });
}

type Shot = { name: string; viewport: { width: number; height: number } };
const SHOTS: Shot[] = [
  { name: "web-board", viewport: { width: 1440, height: 680 } },
];

for (const theme of THEMES) {
  test(`marketing screenshots (${theme})`, async ({ browser }) => {
    for (const shot of SHOTS) {
      const context = await browser.newContext({
        viewport: shot.viewport,
        deviceScaleFactor: 2,
        timezoneId: "UTC",
        locale: "en-US",
        colorScheme: theme,
      });
      const page = await context.newPage();
      try {
        await page.addInitScript((t) => {
          localStorage.setItem(
            "velvet.prefs",
            JSON.stringify({ theme: t, remindersBannerDismissed: true })
          );
        }, theme);
        await page.clock.setFixedTime(NOW);
        await openApp(page);
        await page.evaluate(
          (ms) => window.__velvet!.call({ op: "testNow", ms }),
          NOW.getTime()
        );
        await seed(page);
        await page.getByTestId("list-card").nth(2).waitFor();
        // Sync once so the top bar shows the ordinary "Synced" cloud.
        await page.evaluate(() => window.__velvet!.call({ op: "sync" }));
        await expect(
          page.getByRole("button", { name: /^Synced/ })
        ).toBeVisible();
        await page.evaluate(() => document.fonts.ready);
        await page.mouse.move(0, shot.viewport.height - 1); // no hover state
        await page.waitForTimeout(300);
        await page.screenshot({
          path: path.join(OUT, `${shot.name}_${theme}.png`),
          animations: "disabled",
          caret: "hide",
        });
      } finally {
        await context.close();
      }
    }
  });
}
