import { describe, expect, it } from "vitest";
import { pickerTags, sortTags, typedTag } from "./tags";

const tag = (name: string, open_count = 1) => ({ name, open_count, total_count: open_count + 1 });

describe("typedTag", () => {
  it("drops a # typed first, and turns spaces into - while typing", () => {
    for (const [typed, tag] of [["#errand", "errand"], ["##a", "a"], [" # a", "a"], ["two words", "two-words"], ["two ", "two-"], ["two- ", "two-"], ["two   words", "two-words"], ["a#b", "a#b"], ["-a", "-a"]]) {
      expect(typedTag(typed!)).toBe(tag);
    }
  });
});

describe("sortTags", () => {
  it("is alphabetical whatever the case, as the core's order", () => {
    expect(sortTags(["errand", "Zoo", "Errand", "apple"])).toEqual(["apple", "Errand", "errand", "Zoo"]);
  });
});

describe("pickerTags", () => {
  const all = [tag("errand"), tag("Home"), tag("old", 0), tag("phone"), tag("telephone")];

  it("lists the tags on open tasks and the task's own, with nothing typed", () => {
    expect(pickerTags(all, ["fresh"], "")).toEqual({ tags: ["errand", "fresh", "Home", "phone", "telephone"], create: false, first: null });
    expect(pickerTags(all, ["old"], "").tags).toContain("old");
  });
  it("finds those on completed tasks only when typing", () => {
    expect(pickerTags(all, [], "ol")).toEqual({ tags: ["old"], create: true, first: "old" });
  });
  it("offers the tag that differs only in case first, then those that start with the text", () => {
    expect(pickerTags([...all, tag("ahome"), tag("homework")], [], "home")).toEqual({ tags: ["Home", "homework", "ahome"], create: true, first: "Home" });
    expect(pickerTags([...all, tag("home")], [], "home")).toEqual({ tags: ["home", "Home"], create: false, first: "home" });
    expect(pickerTags(all, [], "phone").tags).toEqual(["phone", "telephone"]);
  });
  it("means a new tag by Enter when the text is only inside another's name", () => {
    expect(pickerTags(all, [], "one")).toEqual({ tags: ["phone", "telephone"], create: true, first: null });
    expect(pickerTags(all, [], "garden")).toEqual({ tags: [], create: true, first: null });
  });
});
