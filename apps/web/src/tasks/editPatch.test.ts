import { describe, expect, it } from "vitest";
import type { EditorValues } from "./TaskEditor";
import { editPatch } from "./editPatch";

const base: EditorValues = { title: "a", details: "", when: null, deadline: null, repeat: null, nag: null, list: null, starred: false, priority: "later", tags: ["a", "b"] };

describe("editPatch", () => {
  it("is empty when nothing changed, whatever the priority", () => {
    expect(editPatch({ ...base }, base)).toEqual({});
  });
  it("sets a priority, and clears it with null", () => {
    expect(editPatch({ ...base, priority: "H" }, base)).toEqual({ priority: "H" });
    expect(editPatch({ ...base, priority: null }, base)).toEqual({ priority: null });
  });
  it("sets and clears the star", () => {
    expect(editPatch({ ...base, starred: true }, base)).toEqual({ starred: true });
    expect(editPatch({ ...base, starred: false }, { ...base, starred: true })).toEqual({ starred: false });
  });
  it("names only the tags added and removed here", () => {
    expect(editPatch({ ...base, tags: ["b", "c"] }, base)).toEqual({ add_tags: ["c"], remove_tags: ["a"] });
    expect(editPatch({ ...base, tags: ["b"] }, base)).toEqual({ remove_tags: ["a"] });
    expect(editPatch({ ...base, tags: ["b", "a"] }, base)).toEqual({});
  });
});
