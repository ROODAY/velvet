// Date labels for task chips. Everything takes the time zone explicitly (Intl with timeZone),
// so results never depend on the machine's zone. Day arithmetic is done on civil dates, so DST
// changes cannot shift a label.
import type { When } from "../core/generated/When";

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

type Civil = { y: number; m: number; d: number };

/** The machine's zone; the one place that reads it. */
export const localTz = (): string => Intl.DateTimeFormat().resolvedOptions().timeZone;

function zoned(ms: number, tz: string): Civil & { h: number; min: number } {
  const out: Record<string, number> = {};
  const fmt = new Intl.DateTimeFormat("en-US", {
    timeZone: tz,
    hourCycle: "h23",
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
  });
  for (const p of fmt.formatToParts(new Date(ms))) if (p.type !== "literal") out[p.type] = Number(p.value);
  return { y: out.year, m: out.month, d: out.day, h: out.hour, min: out.minute };
}

const parseYmd = (s: string): Civil => {
  const [y, m, d] = s.split("-").map(Number);
  return { y, m, d };
};

const dayNumber = (c: Civil): number => Date.UTC(c.y, c.m - 1, c.d) / 86_400_000;
const weekday = (c: Civil): number => new Date(Date.UTC(c.y, c.m - 1, c.d)).getUTCDay();

/** Today's date in `tz` as YYYY-MM-DD. */
export function todayYmd(now: Date, tz: string): string {
  const c = zoned(now.getTime(), tz);
  return ymd(c);
}

/** The date `days` after `ymdStr` (negative for before) as YYYY-MM-DD. */
export function addDays(ymdStr: string, days: number): string {
  const c = parseYmd(ymdStr);
  const t = new Date(Date.UTC(c.y, c.m - 1, c.d + days));
  return ymd({ y: t.getUTCFullYear(), m: t.getUTCMonth() + 1, d: t.getUTCDate() });
}

const ymd = (c: Civil): string => `${String(c.y).padStart(4, "0")}-${String(c.m).padStart(2, "0")}-${String(c.d).padStart(2, "0")}`;

const shortDate = (c: Civil) => `${WEEKDAYS[weekday(c)].slice(0, 3)}, ${MONTHS[c.m - 1]} ${c.d}`;

/** "Today", "Tomorrow", "Yesterday", a weekday (next 6 days), "Mon, Dec 7" (this year), "Dec 7, 2027". */
function dayLabel(c: Civil, now: Date, tz: string): string {
  const today = zoned(now.getTime(), tz);
  const diff = dayNumber(c) - dayNumber(today);
  if (diff === 0) return "Today";
  if (diff === 1) return "Tomorrow";
  if (diff === -1) return "Yesterday";
  if (diff >= 2 && diff <= 6) return WEEKDAYS[weekday(c)];
  if (c.y === today.y) return shortDate(c);
  return `${MONTHS[c.m - 1]} ${c.d}, ${c.y}`;
}

const clock = (h: number, min: number): string => `${h % 12 || 12}:${String(min).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;

export function whenLabel(w: When, now: Date, tz: string): string {
  if ("AllDay" in w) return dayLabel(parseYmd(w.AllDay), now, tz);
  const t = zoned(Date.parse(w.At), tz);
  return `${dayLabel(t, now, tz)}, ${clock(t.h, t.min)}`;
}

export function deadlineLabel(d: string, now: Date, tz: string): string {
  const label = dayLabel(parseYmd(d), now, tz);
  // "Due today", "Due tomorrow", "Due Monday", "Due Sun, Dec 20", "Due Feb 1, 2027"
  return `Due ${["Today", "Tomorrow", "Yesterday"].includes(label) ? label.toLowerCase() : label}`;
}

export function completedLabel(ms: number, tz: string): string {
  return `Completed: ${shortDate(zoned(ms, tz))}`;
}

export function nextLabel(w: When, now: Date, tz: string): string {
  return `Next: ${whenLabel(w, now, tz)}`;
}
