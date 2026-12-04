import { describe, expect, it } from "vitest";
import { msUntilMidnight, todayIn, tzTracker } from "./time";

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

  it("applies a changed zone once, and retries after a failure", async () => {
    let now = "UTC";
    const applied: string[] = [];
    let fail = true;
    const t = tzTracker(
      () => now,
      "UTC",
      (z) => {
        if (fail) throw new Error("boom");
        applied.push(z);
      },
    );
    await t.sync();
    expect(applied).toEqual([]);
    now = "Asia/Tokyo";
    await expect(t.sync()).rejects.toThrow("boom");
    expect(t.current()).toBe("UTC");
    fail = false;
    await t.sync();
    await t.sync();
    expect(applied).toEqual(["Asia/Tokyo"]);
    expect(t.current()).toBe("Asia/Tokyo");
  });
});
