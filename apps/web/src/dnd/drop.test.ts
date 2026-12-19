import { describe, expect, it } from "vitest";
import { computeDrop, type DropInput, type Row } from "./drop";

const top = (id: string): Row => ({ id, depth: 0, parent: null });
const sub = (id: string, parent: string): Row => ({ id, depth: 1, parent });
const base = { list: "MyTasks" as const, sameCard: true, below: false, dx: 0 };
const rows = [top("a"), top("b"), sub("b1", "b"), top("c"), top("d")];
const drop = (p: Partial<DropInput> & { activeId: string; overId: string | null }) =>
  computeDrop({ ...base, rows, activeDepth: rows.find((r) => r.id === p.activeId)?.depth ?? 0, ...p });

describe("computeDrop within a card", () => {
  it("lands below the row it is dragged down onto", () => {
    expect(drop({ activeId: "a", overId: "d" })).toEqual({ list: "MyTasks", parent: null, after: "d" });
  });
  it("lands above the row it is dragged up onto", () => {
    expect(drop({ activeId: "d", overId: "a" })).toEqual({ list: "MyTasks", parent: null, after: null });
    expect(drop({ activeId: "d", overId: "c" })).toEqual({ list: "MyTasks", parent: null, after: "b" });
  });
  it("a drop below a subtask at depth 0 goes after its parent", () => {
    expect(drop({ activeId: "a", overId: "b1" })).toEqual({ list: "MyTasks", parent: null, after: "b" });
  });
  it("is null when nothing changes", () => {
    expect(drop({ activeId: "c", overId: "c" })).toBeNull();
    expect(drop({ activeId: "b1", overId: "b1", activeDepth: 1 })).toBeNull();
  });
  it("dragging right indents under the row above, left outdents", () => {
    expect(drop({ activeId: "c", overId: "c", dx: 40 })).toEqual({ list: "MyTasks", parent: "b", after: "b1" });
    expect(drop({ activeId: "d", overId: "d", dx: 32 })).toEqual({ list: "MyTasks", parent: "c", after: null });
    expect(drop({ activeId: "b1", overId: "b1", dx: -40 })).toEqual({ list: "MyTasks", parent: null, after: "b" });
    expect(drop({ activeId: "b1", overId: "b1", dx: -10 })).toBeNull();
  });
  it("cannot indent the first row", () => {
    expect(drop({ activeId: "a", overId: "a", dx: 60 })).toBeNull();
  });
  it("the subtasks of a dragged task travel with it", () => {
    expect(drop({ activeId: "b", overId: "d" })).toEqual({ list: "MyTasks", parent: null, after: "d" });
    expect(drop({ activeId: "b", overId: "c" })).toEqual({ list: "MyTasks", parent: null, after: "c" });
  });
  it("the card itself (null) means the end", () => {
    expect(drop({ activeId: "a", overId: null })).toEqual({ list: "MyTasks", parent: null, after: "d" });
  });
});

describe("computeDrop into another card", () => {
  const other = [top("x"), top("y")];
  const into = (p: Partial<DropInput>) => computeDrop({ ...base, sameCard: false, rows: other, activeId: "a", activeDepth: 0, list: { Named: "Other" }, overId: "x", ...p });
  it("below or above the over row by pointer half", () => {
    expect(into({ below: true })).toEqual({ list: { Named: "Other" }, parent: null, after: "x" });
    expect(into({ below: false })).toEqual({ list: { Named: "Other" }, parent: null, after: null });
    expect(into({ overId: "y", below: false })).toEqual({ list: { Named: "Other" }, parent: null, after: "x" });
  });
  it("an empty card or its end", () => {
    expect(into({ rows: [], overId: null })).toEqual({ list: { Named: "Other" }, parent: null, after: null });
    expect(into({ overId: null })).toEqual({ list: { Named: "Other" }, parent: null, after: "y" });
  });
  it("a subtask lands at the top level, never under another task", () => {
    const rows = [top("x"), sub("x1", "x"), top("y")];
    const named = { Named: "Other" };
    expect(into({ rows, activeId: "b1", activeDepth: 1, overId: "x", below: true })).toEqual({ list: named, parent: null, after: "x" });
    expect(into({ rows, activeId: "b1", activeDepth: 1, overId: "x1", below: true })).toEqual({ list: named, parent: null, after: "x" });
    expect(into({ rows, activeId: "b1", activeDepth: 1, overId: null })).toEqual({ list: named, parent: null, after: "y" });
  });
  it("indent offset nests under the row above", () => {
    expect(into({ below: true, dx: 40 })).toEqual({ list: { Named: "Other" }, parent: "x", after: null });
  });
});

