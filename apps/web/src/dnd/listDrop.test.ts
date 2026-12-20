import { describe, expect, it } from "vitest";
import type { ListKey } from "../core/generated/ListKey";
import { moveKey } from "../lib/moves";
import { gapAt, gapPos, listDropIndex } from "./listDrop";

const box = (left: number, right: number) => ({ left, right, top: 0, bottom: 10 });
const cards = [box(0, 100), box(110, 210), box(220, 320)];

describe("gapAt", () => {
  it("counts the boxes whose middle is before the pointer", () => {
    expect(gapAt(cards, "x", -5)).toBe(0);
    expect(gapAt(cards, "x", 40)).toBe(0);
    expect(gapAt(cards, "x", 60)).toBe(1);
    expect(gapAt(cards, "x", 200)).toBe(2);
    expect(gapAt(cards, "x", 999)).toBe(3);
    expect(gapAt([{ left: 0, right: 9, top: 0, bottom: 36 }], "y", 20)).toBe(1);
  });
});

describe("gapPos", () => {
  it("is halfway between neighbours, or just outside the ends", () => {
    expect(gapPos(cards, "x", 0)).toBe(-2);
    expect(gapPos(cards, "x", 1)).toBe(105);
    expect(gapPos(cards, "x", 3)).toBe(322);
  });
});

describe("listDropIndex", () => {
  const a: ListKey = { Named: "A" };
  const b: ListKey = { Named: "B" };
  const hidden: ListKey = { Named: "Hidden" };
  const order: ListKey[] = ["MyTasks", a, hidden, b];
  const shown: ListKey[] = ["MyTasks", a, b];
  const names = (o: ListKey[]) => o.map((k) => (k === "MyTasks" ? "My Tasks" : k.Named));
  const drop = (list: ListKey, gap: number) => {
    const to = listDropIndex(order, shown, list, gap);
    return to === null ? null : names(moveKey(order, list, to));
  };

  it("leaves a list dropped next to itself where it is", () => {
    expect(listDropIndex(order, shown, a, 1)).toBeNull();
    expect(listDropIndex(order, shown, a, 2)).toBeNull();
  });
  it("puts it before the list after the gap, past hidden lists", () => {
    expect(drop(b, 0)).toEqual(["B", "My Tasks", "A", "Hidden"]);
    expect(drop(b, 1)).toEqual(["My Tasks", "B", "A", "Hidden"]);
    expect(drop("MyTasks", 2)).toEqual(["A", "Hidden", "My Tasks", "B"]);
  });
  it("puts it after the last list shown in the last gap", () => {
    expect(drop("MyTasks", 3)).toEqual(["A", "Hidden", "B", "My Tasks"]);
    expect(drop(a, 3)).toEqual(["My Tasks", "Hidden", "B", "A"]);
  });
});
