import { localTz, todayYmd, zonedParts } from "../lib/dateLabels";

let tzOverride: string | null = null;

/** Test-only (e2e builds, through the `testTz` request): makes `currentTz` report `tz`; null restores the machine's zone. */
export function setTzOverride(tz: string | null): void {
  tzOverride = tz;
}

/** The machine's zone, read fresh (it can change while the worker lives). */
export const currentTz = (): string => tzOverride ?? localTz();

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
 * Remembers the zone the engine last used. `sync()` reads the zone and, when it differs, calls
 * `apply` first; resolves true when the zone changed. A failing `apply` is reported once to
 * `onError` and the old zone stays; it is retried only when the reported zone changes again.
 * `sync()` never throws.
 */
export function tzTracker(
  read: () => string,
  initial: string,
  apply: (tz: string) => Promise<void> | void,
  onError: (e: unknown, tz: string) => void = () => {},
) {
  let last = initial;
  let failed: string | null = null;
  return {
    current: () => last,
    async sync(): Promise<boolean> {
      const tz = read();
      if (tz === last) {
        failed = null;
        return false;
      }
      if (tz === failed) return false;
      try {
        await apply(tz);
      } catch (e) {
        failed = tz;
        onError(e, tz);
        return false;
      }
      last = tz;
      failed = null;
      return true;
    },
  };
}
