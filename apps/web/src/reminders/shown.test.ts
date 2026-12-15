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
    expect(loadShown()).toEqual({});
  });
  it("returns empty when storage throws or is unset", () => {
    stubStorage("throw");
    expect(loadShown()).toEqual({});
    stubStorage(null);
    expect(loadShown()).toEqual({});
  });
  it("keeps valid entries", () => {
    stubStorage(JSON.stringify({ k: 900, bad: "x", frac: 1.5 }));
    expect(loadShown()).toEqual({ k: 900 });
    expect(SHOWN_KEY).toBe("velvet.shown");
  });
  it("moves the shown map from the Prio-era key", () => {
    const m = new Map([["prio.shown", JSON.stringify({ k: 900 })]]);
    vi.stubGlobal("localStorage", { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) });
    expect(loadShown()).toEqual({ k: 900 });
    expect([...m.keys()]).toEqual(["velvet.shown"]);
  });
});
