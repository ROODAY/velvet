import { describe, expect, it } from "vitest";
import type { EditorValues } from "./TaskEditor";
import { editPatch } from "./editPatch";

const base: EditorValues = { title: "a", details: "", when: null, deadline: null, repeat: null, nag: null, list: null, priority: "later" };

describe("editPatch", () => {
  it("is empty when nothing changed, whatever the priority", () => {
    expect(editPatch({ ...base }, base)).toEqual({});
  });
  it("sets a priority, and clears it with null", () => {
    expect(editPatch({ ...base, priority: "H" }, base)).toEqual({ priority: "H" });
    expect(editPatch({ ...base, priority: null }, base)).toEqual({ priority: null });
  });
});
