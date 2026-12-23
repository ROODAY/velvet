import { describe, expect, it } from "vitest";
import { isOwnPriority, priorityColour, priorityLabel } from "./priority";

describe("priorities", () => {
  const colours = { H: "orange", M: "blue", L: "teal" };
  it("have a colour each, and none for one of the user's own, whatever its name", () => {
    expect(["H", "M", "L"].map((p) => priorityColour(colours, p))).toEqual(["orange", "blue", "teal"]);
    for (const p of [null, "later", "High", "constructor", "toString"]) expect(priorityColour(colours, p)).toBeUndefined();
  });
  it("go by the stored value, not the name", () => {
    expect([isOwnPriority("H"), isOwnPriority("High"), isOwnPriority("constructor")]).toEqual([false, true, true]);
    expect([priorityLabel("H"), priorityLabel("High"), priorityLabel("toString")]).toEqual(["High", "High", "toString"]);
  });
});
