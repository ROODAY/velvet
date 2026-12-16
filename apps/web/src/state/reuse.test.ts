import { describe, expect, test } from "vitest";
import { reuse } from "./reuse";

const task = (id: string, title = id) => ({ id, title, when: { AllDay: "2026-12-15" } });

describe("reuse", () => {
  test("equal data keeps the previous object", () => {
    const prev = [task("a"), task("b")];
    expect(reuse(prev, structuredClone(prev))).toBe(prev);
  });

  test("an item added at the front leaves the others as they were", () => {
    const prev = [task("a"), task("b")];
    const next = reuse(prev, [task("new"), task("a"), task("b")]);
    expect(next.map((t) => t.id)).toEqual(["new", "a", "b"]);
    expect(next[1]).toBe(prev[0]);
    expect(next[2]).toBe(prev[1]);
  });

  test("reordered items are the same objects in the new order", () => {
    const prev = [task("a"), task("b")];
    const next = reuse(prev, [task("b"), task("a")]);
    expect(next).not.toBe(prev);
    expect(next[0]).toBe(prev[1]);
    expect(next[1]).toBe(prev[0]);
  });

  test("a removed item gives a new, shorter array", () => {
    const prev = [task("a"), task("b")];
    const next = reuse(prev, [task("a")]);
    expect(next).toEqual([task("a")]);
    expect(next[0]).toBe(prev[0]);
  });

  test("a changed item is new, and takes the new values", () => {
    const prev = [task("a"), task("b")];
    const next = reuse(prev, [task("a", "renamed"), task("b")]);
    expect(next[0]).toEqual(task("a", "renamed"));
    expect(next[0]).not.toBe(prev[0]);
    expect(next[0].when).toBe(prev[0].when);
    expect(next[1]).toBe(prev[1]);
  });

  test("task nodes and list views are matched by their task and list", () => {
    const node = (id: string) => ({ task: task(id), subtasks: [task(`${id}-sub`)] });
    const view = (key: unknown, ...ids: string[]) => ({ list: { key, name: "x" }, open: ids.map(node), completed: [] });
    const prev = [view("MyTasks", "a"), view({ Id: "1" }, "b")];
    const next = reuse(prev, [view("MyTasks", "new", "a"), view({ Id: "1" }, "b")]);
    expect(next[0].open[1]).toBe(prev[0].open[0]);
    expect(next[0].list).toBe(prev[0].list);
    expect(next[1]).toBe(prev[1]);
  });

  test("a key that appears or goes away is a change", () => {
    expect(reuse<object>({ a: 1 }, { a: 1, b: undefined })).toEqual({ a: 1, b: undefined });
    expect(reuse<object>({ a: 1, b: 2 }, { a: 1 })).toEqual({ a: 1 });
    expect(reuse<unknown>(undefined, { a: 1 })).toEqual({ a: 1 });
    expect(reuse<unknown>({ a: 1 }, null)).toBe(null);
    expect(reuse<unknown>([1], { 0: 1 })).toEqual({ 0: 1 });
  });
});
