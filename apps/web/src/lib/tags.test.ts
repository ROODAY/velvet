import { describe, expect, it } from "vitest";
import { deleteText, followChange, pickerTags, sortTags, typedTag, undoChange } from "./tags";

const tag = (name: string, open_count = 1) => ({ name, open_count, total_count: open_count + 1 });

describe("typedTag", () => {
  it("drops a # typed first, and turns spaces into - once something follows", () => {
    for (const [typed, tag] of [["#errand", "errand"], ["##a", "a"], [" # a", "a"], ["two words", "two-words"], ["two ", "two "], ["two- ", "two- "], ["two- w", "two-w"], ["two   words", "two-words"], ["a#b", "a#b"], ["-a", "-a"]]) {
      expect(typedTag(typed!)).toBe(tag);
    }
  });
});

describe("deleteText", () => {
  it("says how many of the tasks are completed", () => {
    const text = (open_count: number, total_count: number) => deleteText({ name: "a", open_count, total_count });
    expect(text(2, 12)).toBe("10 of them are completed. The tasks stay.");
    expect(text(2, 3)).toBe("1 of them is completed. The tasks stay.");
    expect(text(0, 3)).toBe("All of them are completed. The tasks stay.");
    expect(text(0, 1)).toBe("It is completed. The task stays.");
    expect(text(3, 3)).toBe("The tasks stay.");
    expect(text(1, 1)).toBe("The task stays.");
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
    expect(pickerTags(all, ["fresh"], "")).toEqual({ tags: ["errand", "fresh", "Home", "phone", "telephone"], create: false });
    expect(pickerTags(all, ["old"], "").tags).toContain("old");
  });
  it("finds those on completed tasks only when typing", () => {
    expect(pickerTags(all, [], "ol")).toEqual({ tags: ["old"], create: true });
  });
  it("offers the tag that differs only in case first, then those that start with the text", () => {
    expect(pickerTags([...all, tag("ahome"), tag("homework")], [], "home")).toEqual({ tags: ["Home", "homework", "ahome"], create: true });
    expect(pickerTags([...all, tag("home")], [], "home")).toEqual({ tags: ["home", "Home"], create: false });
    expect(pickerTags(all, [], "phone").tags).toEqual(["phone", "telephone"]);
  });
  it("offers a new tag when none has exactly the name", () => {
    expect(pickerTags(all, [], "one")).toEqual({ tags: ["phone", "telephone"], create: true });
    expect(pickerTags(all, [], "garden")).toEqual({ tags: [], create: true });
  });
});

describe("a tag changed on every task, and its Undo", () => {
  const rename = { tag: "home", to: "house", merged: false };
  const merge = { tag: "home", to: "phone", merged: true };
  const remove = { tag: "home", to: null, merged: false };

  it("follows a rename, a merge and a delete", () => {
    expect(followChange(["a", "home"], rename)).toEqual(["a", "house"]);
    expect(followChange(["home", "phone"], merge)).toEqual(["phone"]);
    expect(followChange(["a", "home"], remove)).toEqual(["a"]);
    expect(followChange(["a"], rename)).toEqual(["a"]);
  });
  it("goes back to what was there before", () => {
    for (const change of [rename, merge, remove])
      for (const before of [["a", "home"], ["home", "phone"], ["phone"], []]) expect(undoChange(followChange(before, change), before, change)).toEqual(before);
  });
  it("keeps what was added and taken out since, by the names there are again", () => {
    expect(undoChange(["b", "house"], ["a", "home"], rename)).toEqual(["home", "b"]);
    expect(undoChange([], ["home"], rename)).toEqual([]);
    expect(undoChange(["house"], [], rename)).toEqual(["home"]);
    expect(undoChange([], ["home", "phone"], merge)).toEqual([]);
    expect(undoChange(["phone"], [], merge)).toEqual(["phone"]);
    expect(undoChange(["b"], ["home"], remove)).toEqual(["home", "b"]);
  });
});
