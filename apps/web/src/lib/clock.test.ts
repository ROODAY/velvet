import { describe, expect, it } from "vitest";
import { HALF_HOUR_LABELS, formatClock, parseClock } from "./clock";

describe("parseClock", () => {
  const ok: [string, number, number][] = [
    ["6pm", 18, 0],
    ["6:30 PM", 18, 30],
    ["12:00 AM", 0, 0],
    ["12 pm", 12, 0],
    ["18:30", 18, 30],
    ["630p", 18, 30],
    ["0930", 9, 30],
    ["9", 9, 0],
    ["11:59 pm", 23, 59],
  ];
  it.each(ok)("%s", (t, h, min) => expect(parseClock(t)).toEqual({ h, min }));
  it.each(["", "abc", "25:00", "13pm", "0pm", "6:75", "6:3"])("rejects %j", (t) => expect(parseClock(t)).toBeNull());
});

describe("options", () => {
  it("has 48 half-hour labels that parse back", () => {
    expect(HALF_HOUR_LABELS).toHaveLength(48);
    expect(HALF_HOUR_LABELS[0]).toBe("12:00 AM");
    expect(HALF_HOUR_LABELS[19]).toBe("9:30 AM");
    expect(HALF_HOUR_LABELS[47]).toBe("11:30 PM");
    for (const l of HALF_HOUR_LABELS) expect(formatClock(parseClock(l)!)).toBe(l);
  });
});
