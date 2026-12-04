import { describe, expect, it } from "vitest";
import type { Reminder } from "../core/generated/Reminder";
import { planReminders, pruneShown, reminderKey } from "./scheduler";

const NOW = Date.parse("2026-12-03T12:00:00Z");
const MIN = 60_000;
const at = (task: string, offsetMs: number): Reminder => ({ task, title: task, fire_at: new Date(NOW + offsetMs).toISOString(), all_day: false });

describe("planReminders", () => {
  it("turns future reminders into timers", () => {
    const r = at("a", 10 * MIN);
    const plan = planReminders([r], NOW, new Set());
    expect(plan.fireNow).toEqual([]);
    expect(plan.timers).toEqual([{ reminder: r, inMs: 10 * MIN }]);
  });

  it("fires a reminder 30 minutes late now", () => {
    const r = at("a", -30 * MIN);
    const plan = planReminders([r], NOW, new Set());
    expect(plan.fireNow).toEqual([r]);
    expect(plan.timers).toEqual([]);
  });

  it("drops a reminder 2 hours late", () => {
    const plan = planReminders([at("a", -120 * MIN)], NOW, new Set());
    expect(plan).toEqual({ fireNow: [], timers: [] });
  });

  it("skips a reminder already shown, past or future", () => {
    const past = at("a", -5 * MIN);
    const future = at("b", 5 * MIN);
    const plan = planReminders([past, future], NOW, new Set([reminderKey(past), reminderKey(future)]));
    expect(plan).toEqual({ fireNow: [], timers: [] });
  });

  it("fires one due exactly now", () => {
    const r = at("a", 0);
    expect(planReminders([r], NOW, new Set()).fireNow).toEqual([r]);
  });
});

describe("pruneShown", () => {
  it("drops entries whose fire time is more than 48 hours old", () => {
    const h = 3_600_000;
    const shown = { old: NOW - 49 * h, edge: NOW - 48 * h, fresh: NOW - h, future: NOW + h };
    expect(pruneShown(shown, NOW)).toEqual({ edge: NOW - 48 * h, fresh: NOW - h, future: NOW + h });
  });
});
