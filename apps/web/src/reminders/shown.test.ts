import { afterEach, describe, expect, it, vi } from "vitest";
import { SHOWN_KEY, loadShown } from "./shown";

const stubStorage = (value: string | null | "throw") =>
  vi.stubGlobal("localStorage", {
    getItem: () => {
      if (value === "throw") throw new Error("denied");
      return value;
    },
  });

afterEach(() => vi.unstubAllGlobals());

describe("loadShown", () => {
  it.each(["{not json", "[1,2]", "null", "42", '{"a":"x","b":null}'])("returns empty or clean data for %s without throwing", (raw) => {
    stubStorage(raw);
    expect(loadShown(1_000)).toEqual({});
  });
  it("returns empty when storage throws or is unset", () => {
    stubStorage("throw");
    expect(loadShown(1_000)).toEqual({});
    stubStorage(null);
    expect(loadShown(1_000)).toEqual({});
  });
  it("keeps valid entries", () => {
    stubStorage(JSON.stringify({ k: 900, bad: "x" }));
    expect(loadShown(1_000)).toEqual({ k: 900 });
    expect(SHOWN_KEY).toBe("prio.shown");
  });
});
