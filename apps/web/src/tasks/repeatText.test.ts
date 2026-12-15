import { describe, expect, it } from "vitest";
import { repeatLine } from "./repeatText";

describe("repeatLine", () => {
  it("shows the text Velvet cannot edit, read-only", () => {
    expect(repeatLine({ repeat: null, repeat_text: "every monday" })).toBe("Repeats: every monday");
  });

  it("shows nothing when Velvet has the repeat as its own rule or there is none", () => {
    expect(repeatLine({ repeat: null, repeat_text: null })).toBeNull();
    expect(repeatLine({ repeat: { freq: "Daily", interval: 1, weekdays: [], monthly: null, end: "Never" }, repeat_text: "every day" })).toBeNull();
  });
});
