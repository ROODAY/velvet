import { describe, expect, it } from "vitest";
import type { When } from "../core/generated/When";
import { civilToIso, completedLabel, deadlineLabel, fullDate, fullDateTime, nextHalfHour, headingLabel, nextLabel, relativeTime, whenLabel } from "./dateLabels";

const LA = "America/Los_Angeles";
const at = (iso: string) => new Date(iso);
const day = (d: string): When => ({ AllDay: d });
const time = (iso: string): When => ({ At: iso });

// 2026-12-03 is a Thursday. 20:00Z is noon in Los Angeles (PST).
const NOON = at("2026-12-03T20:00:00Z");

describe("whenLabel", () => {
  const cases: [string, When, Date, string, string][] = [
    ["today", day("2026-12-03"), NOON, LA, "Today"],
    ["tomorrow", day("2026-12-04"), NOON, LA, "Tomorrow"],
    ["yesterday", day("2026-12-02"), NOON, LA, "Yesterday"],
    ["weekday within 6 days", day("2026-12-05"), NOON, LA, "Saturday"],
    ["6 days ahead is still a weekday", day("2026-12-09"), NOON, LA, "Wednesday"],
    ["7 days ahead uses the date", day("2026-12-10"), NOON, LA, "Thu, Dec 10"],
    ["older than yesterday uses the date", day("2026-11-30"), NOON, LA, "Mon, Nov 30"],
    ["other year", day("2027-12-07"), NOON, LA, "Dec 7, 2027"],
    ["earlier year", day("2025-12-07"), NOON, LA, "Dec 7, 2025"],
    ["timed today", time("2026-12-04T02:00:00Z"), NOON, LA, "Today, 6:00 PM"],
    ["timed far away", time("2026-12-23T17:00:00Z"), NOON, LA, "Wed, Dec 23, 9:00 AM"],
    ["noon and midnight", time("2026-12-04T08:00:00Z"), NOON, LA, "Tomorrow, 12:00 AM"],
    ["12 pm", time("2026-12-03T20:00:00Z"), NOON, LA, "Today, 12:00 PM"],
    // The same instant is a different local day in another zone.
    ["tz decides the day", day("2026-12-04"), at("2026-12-04T03:00:00Z"), "Asia/Tokyo", "Today"],
    ["tz decides the day (LA)", day("2026-12-04"), at("2026-12-04T03:00:00Z"), LA, "Tomorrow"],
    // Year boundary.
    ["new year is tomorrow", day("2027-01-01"), at("2026-12-31T20:00:00Z"), LA, "Tomorrow"],
    ["weekday across the year", day("2027-01-05"), at("2026-12-31T20:00:00Z"), LA, "Tuesday"],
    ["date across the year", day("2027-01-09"), at("2026-12-31T20:00:00Z"), LA, "Jan 9, 2027"],
    ["yesterday across the year", day("2026-12-31"), at("2027-01-01T20:00:00Z"), LA, "Yesterday"],
    // DST starts 2026-03-08 at 02:00 local (10:00Z).
    ["day before DST is tomorrow", day("2026-03-08"), at("2026-03-07T20:00:00Z"), LA, "Tomorrow"],
    ["before the jump", time("2026-03-08T09:30:00Z"), at("2026-03-08T09:00:00Z"), LA, "Today, 1:30 AM"],
    ["after the jump", time("2026-03-08T10:30:00Z"), at("2026-03-08T09:00:00Z"), LA, "Today, 3:30 AM"],
    ["evening of the DST day", time("2026-03-09T02:00:00Z"), at("2026-03-07T20:00:00Z"), LA, "Tomorrow, 7:00 PM"],
    ["day after DST is two days on", day("2026-03-09"), at("2026-03-07T20:00:00Z"), LA, "Monday"],
    // DST ends 2026-11-01 at 02:00 local.
    ["after fall back", time("2026-11-01T10:30:00Z"), at("2026-10-31T20:00:00Z"), LA, "Tomorrow, 2:30 AM"],
  ];
  it.each(cases)("%s", (_n, w, now, tz, want) => {
    expect(whenLabel(w, now, tz)).toBe(want);
  });
});

describe("deadlineLabel", () => {
  const cases: [string, string][] = [
    ["2026-12-03", "Due today"],
    ["2026-12-04", "Due tomorrow"],
    ["2026-12-02", "Due yesterday"],
    ["2026-12-07", "Due Monday"],
    ["2026-12-20", "Due Sun, Dec 20"],
    ["2027-02-01", "Due Feb 1, 2027"],
  ];
  it.each(cases)("%s", (d, want) => {
    expect(deadlineLabel(d, NOON, LA)).toBe(want);
  });
});

describe("completedLabel", () => {
  it("formats the completion day in the zone", () => {
    expect(completedLabel(Date.parse("2026-12-03T20:00:00Z"), LA)).toBe("Completed: Thu, Dec 3");
    // 02:00Z on Dec 4 is still Dec 3 in Los Angeles.
    expect(completedLabel(Date.parse("2026-12-04T02:00:00Z"), LA)).toBe("Completed: Thu, Dec 3");
    expect(completedLabel(Date.parse("2026-12-04T02:00:00Z"), "UTC")).toBe("Completed: Fri, Dec 4");
  });
});

describe("nextLabel", () => {
  it("prefixes the when label", () => {
    expect(nextLabel(day("2026-12-04"), NOON, LA)).toBe("Next: Tomorrow");
    expect(nextLabel(time("2026-12-04T17:00:00Z"), NOON, LA)).toBe("Next: Tomorrow, 9:00 AM");
  });
});

describe("malformed values", () => {
  it("show nothing instead of throwing", () => {
    expect(whenLabel({ At: "not a time" }, NOON, LA)).toBe("");
    expect(whenLabel({ AllDay: "2026-13-45" }, NOON, LA)).toBe("");
    expect(whenLabel({ AllDay: "garbage" }, NOON, LA)).toBe("");
    expect(whenLabel({ AllDay: "" }, NOON, LA)).toBe("");
    expect(whenLabel({ At: undefined } as unknown as When, NOON, LA)).toBe("");
    expect(deadlineLabel("nope", NOON, LA)).toBe("");
    expect(nextLabel({ At: "x" }, NOON, LA)).toBe("");
  });
});

describe("nextHalfHour", () => {
  it("rounds up to the next half hour in the zone", () => {
    // 17:50 PST -> 6:00 PM
    expect(nextHalfHour(at("2026-12-04T01:50:00Z"), LA)).toEqual({ ymd: "2026-12-03", h: 18, min: 0 });
    expect(nextHalfHour(at("2026-12-04T01:10:00Z"), LA)).toEqual({ ymd: "2026-12-03", h: 17, min: 30 });
    // Exactly on a boundary goes to the next one.
    expect(nextHalfHour(at("2026-12-04T01:30:00Z"), LA)).toEqual({ ymd: "2026-12-03", h: 18, min: 0 });
  });
  it("rolls past midnight into tomorrow", () => {
    expect(nextHalfHour(at("2026-12-04T07:45:00Z"), LA)).toEqual({ ymd: "2026-12-04", h: 0, min: 0 });
  });
});

describe("civilToIso", () => {
  it("converts wall clock time in a zone to UTC", () => {
    expect(civilToIso("2026-12-03", 18, 0, LA)).toBe("2026-12-04T02:00:00Z");
    expect(civilToIso("2026-07-03", 18, 0, LA)).toBe("2026-07-04T01:00:00Z");
    expect(civilToIso("2026-12-03", 9, 30, "Asia/Kolkata")).toBe("2026-12-03T04:00:00Z");
  });
  it("is stable across DST changes", () => {
    expect(civilToIso("2026-03-08", 1, 30, LA)).toBe("2026-03-08T09:30:00Z");
    expect(civilToIso("2026-03-08", 3, 30, LA)).toBe("2026-03-08T10:30:00Z");
  });
});

describe("fullDate", () => {
  it("gives the date in the zone, with its year", () => {
    expect(fullDate(Date.UTC(2026, 11, 11, 7, 0), "UTC")).toBe("Dec 11, 2026");
    expect(fullDate(Date.UTC(2027, 0, 1, 7, 0), LA)).toBe("Dec 31, 2026");
  });
});

describe("fullDateTime", () => {
  it("gives the date and the time in the zone", () => {
    expect(fullDateTime(Date.UTC(2027, 0, 31, 8, 0), LA)).toBe("Jan 31, 2027, 12:00 AM");
    expect(fullDateTime(Date.UTC(2026, 11, 11, 21, 7), "UTC")).toBe("Dec 11, 2026, 9:07 PM");
  });
});

describe("relativeTime", () => {
  const now = Date.UTC(2026, 11, 3, 15, 0, 0);
  const ago = (ms: number) => relativeTime(now - ms, now, "UTC");
  it("says just now under a minute (and for clock skew into the future)", () => {
    expect(ago(0)).toBe("just now");
    expect(ago(59_999)).toBe("just now");
    expect(ago(-5_000)).toBe("just now");
  });
  it("counts minutes under an hour", () => {
    expect(ago(60_000)).toBe("1 min ago");
    expect(ago(5 * 60_000)).toBe("5 min ago");
    expect(ago(59 * 60_000 + 59_000)).toBe("59 min ago");
  });
  it("counts hours under a day", () => {
    expect(ago(60 * 60_000)).toBe("1 hr ago");
    expect(ago(2 * 3_600_000 + 1)).toBe("2 hr ago");
    expect(ago(23 * 3_600_000 + 59 * 60_000)).toBe("23 hr ago");
  });
  it("falls back to a date, with the year when it is not this year", () => {
    expect(ago(24 * 3_600_000)).toBe("Dec 2");
    expect(relativeTime(Date.UTC(2026, 0, 5, 12), now, "UTC")).toBe("Jan 5");
    expect(relativeTime(Date.UTC(2025, 11, 30, 12), now, "UTC")).toBe("Dec 30, 2025");
  });
  it("uses the given zone for the date", () => {
    expect(relativeTime(Date.UTC(2026, 10, 1, 23, 30), now, "Asia/Tokyo")).toBe("Nov 2");
  });
});

describe("headingLabel", () => {
  it("names each group as the core does", () => {
    expect(headingLabel("Past", NOON, LA)).toBe("Past");
    expect(headingLabel("Today", NOON, LA)).toBe("Today");
    expect(headingLabel("Tomorrow", NOON, LA)).toBe("Tomorrow");
    expect(headingLabel("NoDate", NOON, LA)).toBe("No date");
    expect(headingLabel("NoDeadline", NOON, LA)).toBe("No deadline");
  });
  it("names a priority, one of the user's own by its text", () => {
    const labels = ["H", "M", "L", "later", "constructor", null].map((p) => headingLabel({ Priority: p }, NOON, LA));
    expect(labels).toEqual(["High", "Medium", "Low", "later", "constructor", "No priority"]);
  });
  it("gives a weekday and date, with the year only in another year", () => {
    expect(headingLabel({ On: "2026-12-19" }, NOON, LA)).toBe("Sat, Dec 19");
    expect(headingLabel({ On: "2027-01-02" }, NOON, LA)).toBe("Sat, Jan 2, 2027");
  });
});
