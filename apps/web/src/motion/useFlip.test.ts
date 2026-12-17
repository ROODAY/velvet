import { describe, expect, it } from "vitest";
import { afterSlide, flipDeltas } from "./useFlip";

const m = (o: Record<string, number>) => new Map(Object.entries(o));

describe("flipDeltas", () => {
  it("slides a moved row from its old place", () => {
    expect(flipDeltas(m({ a: 0, b: 32 }), m({ a: 32, b: 0 }), m({}))).toEqual(m({ a: -32, b: 32 }));
  });

  it("gives a new row nothing", () => {
    expect(flipDeltas(m({ a: 0 }), m({ n: 0, a: 32 }), m({}))).toEqual(m({ a: -32 }));
  });

  it("leaves a row that moved less than a pixel", () => {
    expect(flipDeltas(m({ a: 0, b: 32 }), m({ a: 0.5, b: 64 }), m({}))).toEqual(m({ b: -32 }));
  });

  it("continues a row mid-animation from where it is on screen", () => {
    // b was sliding down from 0 to 32 and is drawn 12 px above its place (at 20); now its place is 64.
    expect(flipDeltas(m({ a: 0, b: 32 }), m({ a: 0, b: 64 }), m({ b: -12 }))).toEqual(m({ b: 32 - 12 - 64 }));
  });

  it("leaves a running animation alone when the row's place didn't change", () => {
    expect(flipDeltas(m({ b: 32 }), m({ b: 32 }), m({ b: -12 }))).toEqual(m({}));
  });
});

describe("afterSlide", () => {
  it("draws it where it was when the list got shorter or taller", () => {
    expect(afterSlide(300, 258, 0, true, true)).toBe(42);
    expect(afterSlide(258, 300, 0, true, true)).toBe(-42);
  });

  it("continues a running slide from where it is drawn", () => {
    // Drawn 20 px below its place (sliding up), and the list shrinks by another 42.
    expect(afterSlide(258, 216, 20, true, true)).toBe(62);
  });

  it("leaves a running slide alone when the list's height didn't change", () => {
    expect(afterSlide(258, 258.5, 20, true, true)).toBeUndefined();
  });

  it("doesn't slide far from the screen, nor into or out of an empty list", () => {
    expect(afterSlide(300, 258, 0, true, false)).toBe(0);
    expect(afterSlide(300, 258, 0, false, true)).toBe(0);
  });
});
