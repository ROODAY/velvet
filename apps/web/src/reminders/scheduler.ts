import type { FireNow } from "../core/generated/FireNow";
import type { Reminder } from "../core/generated/Reminder";
import type { ReminderPlan } from "../core/generated/ReminderPlan";
import type { EngineClient } from "../engine/client";

/**
 * How far back the page asks the core for reminders. Only the query window: the core's own late window
 * (the same hour) decides what still fires, so this just has to be at least that long.
 */
export const LATE_WINDOW_MS = 3_600_000;

/** Shown keys with the fire time (ms) of each. */
export type ShownMap = Record<string, number>;

export type { FireNow, ReminderPlan };

/** The core's reminder policy, run in the worker: what to show now and what to arm a timer for. */
export function planReminders(engine: EngineClient, list: Reminder[], nowMs: number, shown: ShownMap): Promise<ReminderPlan> {
  return engine.call<ReminderPlan>({ op: "planReminders", list, nowMs, shown });
}

/** Drops shown keys the core says are too old to matter. */
export function pruneShown(engine: EngineClient, shown: ShownMap, nowMs: number): Promise<ShownMap> {
  return engine.call<ShownMap>({ op: "pruneShown", shown, nowMs });
}
