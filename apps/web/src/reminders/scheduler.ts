import type { Reminder } from "../core/generated/Reminder";

/** A reminder this much past its time (or less) still fires, marked late; older ones are dropped. */
export const LATE_WINDOW_MS = 3_600_000;
/** Shown keys are forgotten once their fire time is this old. */
export const SHOWN_KEEP_MS = 48 * 3_600_000;

/** What identifies one showing of a reminder: the task and its fire time (a rescheduled task fires again). */
export const reminderKey = (r: Reminder): string => r.task + r.fire_at;

export type Plan = { fireNow: Reminder[]; timers: { reminder: Reminder; inMs: number }[] };

/**
 * Splits the core's reminders (any window) into those to show now (due, less than an hour late) and
 * those to arm a timer for. Reminders already shown are skipped; older ones are dropped.
 */
export function planReminders(list: Reminder[], nowMs: number, shown: Set<string>): Plan {
  const plan: Plan = { fireNow: [], timers: [] };
  for (const reminder of list) {
    if (shown.has(reminderKey(reminder))) continue;
    const at = Date.parse(reminder.fire_at);
    if (Number.isNaN(at)) continue;
    if (at > nowMs) plan.timers.push({ reminder, inMs: at - nowMs });
    else if (nowMs - at < LATE_WINDOW_MS) plan.fireNow.push(reminder);
  }
  return plan;
}

/** A reminder this far past its time is announced as late (smaller gaps are timer delay, e.g. a throttled background tab). */
export const LATE_AFTER_MS = 5 * 60_000;

/** Whether a reminder due at `fireMs` shown at `nowMs` is announced as late. */
export const isLate = (fireMs: number, nowMs: number): boolean => nowMs - fireMs >= LATE_AFTER_MS;

/** Shown keys with the fire time (ms) of each. */
export type ShownMap = Record<string, number>;

/** Drops entries whose fire time is older than 48 hours. */
export function pruneShown(shown: ShownMap, nowMs: number): ShownMap {
  return Object.fromEntries(Object.entries(shown).filter(([, firedAt]) => nowMs - firedAt <= SHOWN_KEEP_MS));
}
