import { localTz, todayYmd, zonedParts } from "../lib/dateLabels";

/** The machine's zone, read fresh (it can change while the worker lives). */
export const currentTz = localTz;

/** The calendar date in `tz` as YYYY-MM-DD. */
export function todayIn(tz: string, now: number = Date.now()): string {
  return todayYmd(new Date(now), tz);
}

/** Milliseconds from `now` to the next local midnight in `tz` (at least 1). */
export function msUntilMidnight(tz: string, now: number = Date.now()): number {
  const p = zonedParts(now, tz);
  const elapsed = ((p.h * 60 + p.min) * 60 + p.s) * 1000 + (((now % 1000) + 1000) % 1000);
  return Math.max(1, 24 * 3600 * 1000 - elapsed);
}

/**
 * Remembers the zone the engine last used. `sync()` reads the zone and, when it differs,
 * calls `apply` first; a failed apply is retried on the next call.
 */
export function tzTracker(read: () => string, initial: string, apply: (tz: string) => Promise<void> | void) {
  let last = initial;
  return {
    current: () => last,
    async sync(): Promise<void> {
      const tz = read();
      if (tz === last) return;
      await apply(tz);
      last = tz;
    },
  };
}
