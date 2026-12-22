// Date labels for task chips. Everything takes the time zone explicitly (Intl with timeZone),
// so results never depend on the machine's zone. Day arithmetic is done on civil dates, so DST
// changes cannot shift a label.
import type { Heading } from "../core/generated/Heading";
import type { When } from "../core/generated/When";

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

type Civil = { y: number; m: number; d: number };

/** The machine's zone; the one place that reads it. */
export const localTz = (): string => Intl.DateTimeFormat().resolvedOptions().timeZone;

export type Zoned = Civil & { h: number; min: number; s: number };

/** The wall-clock parts of the instant `ms` in `tz`. */
export function zonedParts(ms: number, tz: string): Zoned {
  const out: Record<string, number> = {};
  const fmt = new Intl.DateTimeFormat("en-US", {
    timeZone: tz,
    hourCycle: "h23",
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
  });
  for (const p of fmt.formatToParts(new Date(ms))) if (p.type !== "literal") out[p.type] = Number(p.value);
  return { y: out.year, m: out.month, d: out.day, h: out.hour, min: out.minute, s: out.second };
}

/** Parses YYYY-MM-DD; null when malformed or not a real date. */
function parseYmd(s: string): Civil | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  if (!m) return null;
  const c = { y: Number(m[1]), m: Number(m[2]), d: Number(m[3]) };
  const t = new Date(Date.UTC(c.y, c.m - 1, c.d));
  return t.getUTCFullYear() === c.y && t.getUTCMonth() === c.m - 1 && t.getUTCDate() === c.d ? c : null;
}

const dayNumber = (c: Civil): number => Date.UTC(c.y, c.m - 1, c.d) / 86_400_000;
const weekday = (c: Civil): number => new Date(Date.UTC(c.y, c.m - 1, c.d)).getUTCDay();

/** Today's date in `tz` as YYYY-MM-DD. */
export function todayYmd(now: Date, tz: string): string {
  const c = zonedParts(now.getTime(), tz);
  return ymd(c);
}

/** The date `days` after `ymdStr` (negative for before) as YYYY-MM-DD. */
export function addDays(ymdStr: string, days: number): string {
  const c = parseYmd(ymdStr) ?? { y: 1970, m: 1, d: 1 };
  const t = new Date(Date.UTC(c.y, c.m - 1, c.d + days));
  return ymd({ y: t.getUTCFullYear(), m: t.getUTCMonth() + 1, d: t.getUTCDate() });
}

const ymd = (c: Civil): string => `${String(c.y).padStart(4, "0")}-${String(c.m).padStart(2, "0")}-${String(c.d).padStart(2, "0")}`;

const shortDate = (c: Civil) => `${WEEKDAYS[weekday(c)].slice(0, 3)}, ${MONTHS[c.m - 1]} ${c.d}`;

/** "Today", "Tomorrow", "Yesterday", a weekday (next 6 days), "Mon, Dec 7" (this year), "Dec 7, 2027". */
function dayLabel(c: Civil, now: Date, tz: string): string {
  const today = zonedParts(now.getTime(), tz);
  const diff = dayNumber(c) - dayNumber(today);
  if (diff === 0) return "Today";
  if (diff === 1) return "Tomorrow";
  if (diff === -1) return "Yesterday";
  if (diff >= 2 && diff <= 6) return WEEKDAYS[weekday(c)];
  if (c.y === today.y) return shortDate(c);
  return `${MONTHS[c.m - 1]} ${c.d}, ${c.y}`;
}

const clock = (h: number, min: number): string => `${h % 12 || 12}:${String(min).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;

/** "" when the value is malformed, so a bad task still renders (without its chip). */
export function whenLabel(w: When, now: Date, tz: string): string {
  if ("AllDay" in w) {
    const c = typeof w.AllDay === "string" ? parseYmd(w.AllDay) : null;
    return c ? dayLabel(c, now, tz) : "";
  }
  const ms = typeof w.At === "string" ? Date.parse(w.At) : NaN;
  if (Number.isNaN(ms)) return "";
  const t = zonedParts(ms, tz);
  return `${dayLabel(t, now, tz)}, ${clock(t.h, t.min)}`;
}

export function deadlineLabel(d: string, now: Date, tz: string): string {
  const c = typeof d === "string" ? parseYmd(d) : null;
  if (!c) return "";
  const label = dayLabel(c, now, tz);
  // "Due today", "Due tomorrow", "Due Monday", "Due Sun, Dec 20", "Due Feb 1, 2027"
  return `Due ${["Today", "Tomorrow", "Yesterday"].includes(label) ? label.toLowerCase() : label}`;
}

export function completedLabel(ms: number, tz: string): string {
  return `Completed: ${shortDate(zonedParts(ms, tz))}`;
}

export function nextLabel(w: When, now: Date, tz: string): string {
  const l = whenLabel(w, now, tz);
  return l === "" ? "" : `Next: ${l}`;
}

/** The instant (ISO, UTC) at which the wall clock in `tz` reads `ymdStr` `h:min`. */
export function civilToIso(ymdStr: string, h: number, min: number, tz: string): string {
  const c = parseYmd(ymdStr);
  if (!c) throw new Error(`bad date ${ymdStr}`);
  const asUtc = Date.UTC(c.y, c.m - 1, c.d, h, min);
  const offsetAt = (ms: number) => {
    const z = zonedParts(ms, tz);
    return Date.UTC(z.y, z.m - 1, z.d, z.h, z.min) - ms;
  };
  let t = asUtc - offsetAt(asUtc);
  const again = offsetAt(t);
  if (asUtc - again !== t) t = asUtc - again;
  return new Date(t).toISOString().replace(".000Z", "Z");
}

/** The next half hour boundary strictly after `now`, as a wall-clock date and time in `tz` (may roll to tomorrow). */
export function nextHalfHour(now: Date, tz: string): { ymd: string; h: number; min: number } {
  const z = zonedParts(now.getTime(), tz);
  const total = (Math.floor((z.h * 60 + z.min) / 30) + 1) * 30;
  const day = ymd(z);
  return total >= 24 * 60 ? { ymd: addDays(day, 1), h: 0, min: 0 } : { ymd: day, h: Math.floor(total / 60), min: total % 60 };
}

/** The weekday (0 = Sunday) of a YYYY-MM-DD date. */
export function weekdayOf(ymdStr: string): number {
  const c = parseYmd(ymdStr);
  return c ? weekday(c) : 0;
}

/** The date of the instant `ms` in `tz`, with its year: "Dec 11, 2026". */
export function fullDate(ms: number, tz: string): string {
  const c = zonedParts(ms, tz);
  return `${MONTHS[c.m - 1]} ${c.d}, ${c.y}`;
}

/** The date and time of the instant `ms` in `tz`: "Jan 31, 2027, 12:00 AM". */
export function fullDateTime(ms: number, tz: string): string {
  const c = zonedParts(ms, tz);
  return `${fullDate(ms, tz)}, ${clock(c.h, c.min)}`;
}

/** "just now", "5 min ago", "2 hr ago", else the date ("Dec 2", or "Dec 30, 2025" in another year). */
export function relativeTime(ms: number, nowMs: number, tz: string): string {
  const age = nowMs - ms;
  if (age < 60_000) return "just now";
  if (age < 3_600_000) return `${Math.floor(age / 60_000)} min ago`;
  if (age < 86_400_000) return `${Math.floor(age / 3_600_000)} hr ago`;
  const c = zonedParts(ms, tz);
  const label = `${MONTHS[c.m - 1]} ${c.d}`;
  return c.y === zonedParts(nowMs, tz).y ? label : `${label}, ${c.y}`;
}

const PRIORITIES = new Map([["H", "High"], ["M", "Medium"], ["L", "Low"]]);

/** The text of a date, deadline or priority group heading; the same wording as the core's `heading_label`. */
export function headingLabel(h: Heading, now: Date, tz: string): string {
  if (h === "Past" || h === "Today" || h === "Tomorrow") return h;
  if (h === "NoDate") return "No date";
  if (h === "NoDeadline") return "No deadline";
  if ("Priority" in h) return h.Priority === null ? "No priority" : (PRIORITIES.get(h.Priority) ?? h.Priority);
  const c = parseYmd(h.On);
  if (!c) return "";
  const label = shortDate(c);
  return c.y === zonedParts(now.getTime(), tz).y ? label : `${label}, ${c.y}`;
}
