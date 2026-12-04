function parts(tz: string, now: number): Record<string, number> {
  const fmt = new Intl.DateTimeFormat("en-US", {
    timeZone: tz,
    hourCycle: "h23",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
  const out: Record<string, number> = {};
  for (const p of fmt.formatToParts(new Date(now))) {
    if (p.type !== "literal") out[p.type] = Number(p.value);
  }
  return out;
}

/** The calendar date in `tz` as YYYY-MM-DD. */
export function todayIn(tz: string, now: number = Date.now()): string {
  const p = parts(tz, now);
  const pad = (n: number, w: number) => String(n).padStart(w, "0");
  return `${pad(p.year, 4)}-${pad(p.month, 2)}-${pad(p.day, 2)}`;
}

/** Milliseconds from `now` to the next local midnight in `tz` (at least 1). */
export function msUntilMidnight(tz: string, now: number = Date.now()): number {
  const p = parts(tz, now);
  const elapsed = ((p.hour * 60 + p.minute) * 60 + p.second) * 1000 + (((now % 1000) + 1000) % 1000);
  return Math.max(1, 24 * 3600 * 1000 - elapsed);
}
