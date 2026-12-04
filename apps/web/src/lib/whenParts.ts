import type { When } from "../core/generated/When";
import type { Clock } from "./clock";
import { civilToIso, todayYmd, zonedParts } from "./dateLabels";

export type WhenParts = { ymd: string; time: Clock | null };

/** A task's date as a day and an optional wall-clock time in `tz`; today (no time) when there is none. */
export function whenToParts(when: When | null, now: Date, tz: string): WhenParts {
  if (when && "AllDay" in when && typeof when.AllDay === "string") return { ymd: when.AllDay, time: null };
  if (when && "At" in when) {
    const ms = Date.parse(when.At);
    if (!Number.isNaN(ms)) {
      const z = zonedParts(ms, tz);
      return { ymd: todayYmd(new Date(ms), tz), time: { h: z.h, min: z.min } };
    }
  }
  return { ymd: todayYmd(now, tz), time: null };
}

export function partsToWhen({ ymd, time }: WhenParts, tz: string): When {
  return time ? { At: civilToIso(ymd, time.h, time.min, tz) } : { AllDay: ymd };
}
