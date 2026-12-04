// Time-of-day text: the 30-minute dropdown options and parsing of typed times.

export type Clock = { h: number; min: number };

export const formatClock = ({ h, min }: Clock): string => `${h % 12 || 12}:${String(min).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;

/** "12:00 AM", "12:30 AM", ... "11:30 PM". */
export const HALF_HOURS: Clock[] = Array.from({ length: 48 }, (_, i) => ({ h: Math.floor(i / 2), min: (i % 2) * 30 }));
export const HALF_HOUR_LABELS = HALF_HOURS.map(formatClock);

/**
 * Parses a typed time: "6pm", "6:30 PM", "18:30", "630p", "0930", "9". Without am/pm the hour is
 * read as 24-hour (so "9" is 9 AM and "13" is 1 PM). Returns null when it is not a time.
 */
export function parseClock(text: string): Clock | null {
  const m = /^\s*(\d{1,2})(?::?(\d{2}))?\s*([ap])?\.?m?\.?\s*$/i.exec(text);
  if (!m) return null;
  let h = Number(m[1]);
  const min = m[2] === undefined ? 0 : Number(m[2]);
  const mer = m[3]?.toLowerCase();
  if (min > 59) return null;
  if (mer) {
    if (h < 1 || h > 12) return null;
    h = (h % 12) + (mer === "p" ? 12 : 0);
  } else if (h > 23) return null;
  return { h, min };
}
