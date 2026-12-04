import { describe, expect, it } from "vitest";
import { msUntilMidnight, todayIn } from "./time";

describe("time", () => {
  it("computes the date in the given zone", () => {
    const t = Date.UTC(2026, 11, 3, 23, 30, 0);
    expect(todayIn("UTC", t)).toBe("2026-12-03");
    expect(todayIn("Asia/Tokyo", t)).toBe("2026-12-04");
    expect(todayIn("America/Los_Angeles", t)).toBe("2026-12-03");
  });

  it("computes the time to the next local midnight", () => {
    const t = Date.UTC(2026, 11, 3, 23, 30, 0);
    expect(msUntilMidnight("UTC", t)).toBe(30 * 60 * 1000);
    expect(msUntilMidnight("Asia/Tokyo", t)).toBe(15.5 * 3600 * 1000);
  });
});
