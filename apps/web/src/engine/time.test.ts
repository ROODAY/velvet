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

  it("applies a changed zone once; a failing zone is reported once and the old zone stays", async () => {
    let now = "UTC";
    const applied: string[] = [];
    const errors: string[] = [];
    let fail = true;
    const t = tzTracker(
      () => now,
      "UTC",
      (z) => {
        if (fail) throw new Error("boom");
        applied.push(z);
      },
      (_e, z) => errors.push(z),
    );
    expect(await t.sync()).toBe(false);
    now = "Bad/Zone";
    expect(await t.sync()).toBe(false);
    expect(await t.sync()).toBe(false);
    expect(errors).toEqual(["Bad/Zone"]);
    expect(t.current()).toBe("UTC");
    fail = false;
    now = "Asia/Tokyo";
    expect(await t.sync()).toBe(true);
    expect(await t.sync()).toBe(false);
    expect(applied).toEqual(["Asia/Tokyo"]);
    expect(t.current()).toBe("Asia/Tokyo");
  });
});
