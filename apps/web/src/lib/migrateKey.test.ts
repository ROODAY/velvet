import { describe, expect, it } from "vitest";
import { migrateStorageKey } from "./migrateKey";

const store = (init: Record<string, string>) => {
  const m = new Map(Object.entries(init));
  return { m, getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) };
};

describe("migrateStorageKey", () => {
  it("copies the old value to the new key and removes the old key", () => {
    const s = store({ "prio.prefs": "A" });
    migrateStorageKey("velvet.prefs", "prio.prefs", s);
    expect([...s.m]).toEqual([["velvet.prefs", "A"]]);
  });

  it("ignores the old value when the new key exists, and removes it", () => {
    const s = store({ "prio.prefs": "A", "velvet.prefs": "B" });
    migrateStorageKey("velvet.prefs", "prio.prefs", s);
    expect([...s.m]).toEqual([["velvet.prefs", "B"]]);
  });

  it("does nothing without an old key, and survives a failing storage", () => {
    const s = store({});
    migrateStorageKey("velvet.prefs", "prio.prefs", s);
    expect(s.m.size).toBe(0);
    expect(() => migrateStorageKey("a", "b", { getItem: () => { throw new Error("x"); }, setItem: () => undefined, removeItem: () => undefined })).not.toThrow();
  });
});
