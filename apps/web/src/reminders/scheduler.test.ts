import { describe, expect, it, vi } from "vitest";
import type { Reminder } from "../core/generated/Reminder";
import type { EngineClient } from "../engine/client";
import { planReminders, pruneShown } from "./scheduler";

// The policy itself (windows, late, shown skipping, pruning) is tested in the core (crates/velvet-core/src/reminders.rs).
const engineReturning = (result: unknown) => {
  const call = vi.fn().mockResolvedValue(result);
  return { engine: { call } as unknown as EngineClient, call };
};

describe("scheduler wrappers", () => {
  it("planReminders forwards to the worker op and returns its plan", async () => {
    const plan = { fire_now: [], timers: [] };
    const { engine, call } = engineReturning(plan);
    const list: Reminder[] = [{ task: "t", title: "a", fire_at: "2026-12-03T12:00:00Z", all_day: false, nag: null }];
    await expect(planReminders(engine, list, 5, { k: 1 })).resolves.toBe(plan);
    expect(call).toHaveBeenCalledWith({ op: "planReminders", list, nowMs: 5, shown: { k: 1 } });
  });

  it("pruneShown forwards to the worker op and returns its map", async () => {
    const { engine, call } = engineReturning({ k: 1 });
    await expect(pruneShown(engine, { k: 1, old: 0 }, 9)).resolves.toEqual({ k: 1 });
    expect(call).toHaveBeenCalledWith({ op: "pruneShown", shown: { k: 1, old: 0 }, nowMs: 9 });
  });
});
