import { describe, expect, it, vi } from "vitest";
import { undoLast } from "./undo";

const said = async (call: () => Promise<unknown>, done?: string) => {
  const say = vi.fn();
  await undoLast({ call: call as never }, say, done);
  return say.mock.calls.map(([m]) => m as string);
};

describe("undoLast", () => {
  it("says nothing when the change was undone", async () => {
    expect(await said(() => Promise.resolve({ Undone: true }))).toEqual([]);
  });
  it("says `done` when the change was undone", async () => {
    expect(await said(() => Promise.resolve({ Undone: true }), "Undone")).toEqual(["Undone"]);
  });
  it("says so when nothing was undone, or it failed", async () => {
    expect(await said(() => Promise.resolve({ Undone: false }))).toEqual(["Couldn't undo"]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(await said(() => Promise.reject(new Error("no")))).toEqual(["Couldn't undo"]);
    expect(await said(() => Promise.resolve({ Undone: false }), "Undone")).toEqual(["Couldn't undo"]);
    expect(await said(() => Promise.reject(new Error("no")), "Undone")).toEqual(["Couldn't undo"]);
  });
  it("answers whether it was undone", async () => {
    expect(await undoLast({ call: (() => Promise.resolve({ Undone: true })) as never }, vi.fn())).toBe(true);
    expect(await undoLast({ call: (() => Promise.resolve({ Undone: false })) as never }, vi.fn())).toBe(false);
  });
});
