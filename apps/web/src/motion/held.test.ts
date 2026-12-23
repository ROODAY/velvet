import { afterEach, describe, expect, it, vi } from "vitest";
import type { Heading } from "../core/generated/Heading";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { type Held, HeldStore, idsOf, withHeld } from "./held";

const item = (id: string, parent: string | null = null): TaskItem => ({
  id,
  title: id,
  details: "",
  list: "MyTasks",
  parent,
  when: null,
  deadline: null,
  starred: false,
  overdue: false,
  completed: false,
  completed_at: null,
  repeat: null,
  repeat_text: null,
  next: null,
  nag: null,
  priority: null,
  tags: [],
  created: null,
});
const node = (id: string, subtasks: string[] = [], heading: Heading | null = null): TaskNode => ({ task: item(id), subtasks: subtasks.map((s) => item(s, id)), open_subtasks: subtasks.length, has_subtasks: subtasks.length > 0, heading });
const nodes = (...ids: string[]) => ids.map((id) => node(id));
const held = (...entries: [string, string | null][]) => new Map<string, Held>(entries.map(([id, successor]) => [id, { item: item(id), until: 0, successor }]));
/** Each row as "id" (open) or "id✓" (a held copy), subtasks in brackets. */
const shape = (ns: TaskNode[]) => ns.map((n) => (n.task.completed ? `${n.task.id}✓` : n.task.id) + (n.subtasks.length ? `[${n.subtasks.map((s) => (s.completed ? `${s.id}✓` : s.id)).join(",")}]` : ""));

describe("withHeld", () => {
  it("returns next itself when nothing is held", () => {
    const next = nodes("a", "c");
    expect(withHeld(nodes("a", "b", "c"), next, new Map())).toBe(next);
  });

  it("puts a held task back at its old place, marked completed", () => {
    expect(shape(withHeld(nodes("a", "b", "c"), nodes("a", "c"), held(["b", null])))).toEqual(["a", "b✓", "c"]);
  });

  it("puts a held task that was last back at the end", () => {
    expect(shape(withHeld(nodes("a", "b", "c"), nodes("a", "b"), held(["c", null])))).toEqual(["a", "b", "c✓"]);
  });

  it("puts a held task first when nothing before it remains", () => {
    expect(shape(withHeld(nodes("a", "b", "c"), nodes("c"), held(["b", null])))).toEqual(["b✓", "c"]);
  });

  it("adds no copy once the task is back in next (undo)", () => {
    const next = nodes("a", "b", "c");
    expect(withHeld(nodes("a", "b", "c"), next, held(["b", null]))).toBe(next);
  });

  it("hides a held task's successor, and shows it once released", () => {
    const prev = nodes("a", "b", "c");
    const next = nodes("a", "c", "b2");
    const during = withHeld(prev, next, held(["b", "b2"]));
    expect(shape(during)).toEqual(["a", "b✓", "c"]);
    expect(withHeld(during, next, new Map())).toBe(next);
  });

  it("puts a held subtask back under its parent", () => {
    const prev = [node("p", ["x", "y", "z"]), node("q")];
    expect(shape(withHeld(prev, [node("p", ["x", "z"]), node("q")], held(["y", null])))).toEqual(["p[x,y✓,z]", "q"]);
  });

  it("brings a held task back with the subtasks it had", () => {
    const prev = [node("a"), node("p", ["x", "y"]), node("q")];
    expect(shape(withHeld(prev, nodes("a", "q"), held(["p", null])))).toEqual(["a", "p✓[x✓,y✓]", "q"]);
  });

  it("keeps two adjacent held tasks in their order", () => {
    expect(shape(withHeld(nodes("a", "b", "c", "d"), nodes("a", "d"), held(["c", null], ["b", null])))).toEqual(["a", "b✓", "c✓", "d"]);
  });

  it("keeps a copy's object between merges, so its row isn't drawn again", () => {
    const h = held(["b", null]);
    const first = withHeld(nodes("a", "b", "c"), nodes("a", "c"), h);
    const second = withHeld(first, [node("z"), ...nodes("a", "c")], h);
    expect(shape(second)).toEqual(["z", "a", "b✓", "c"]);
    expect(second[2]).toBe(first[1]);
  });

  it("ignores held tasks this list never showed", () => {
    const next = nodes("a");
    expect(withHeld(nodes("a"), next, held(["elsewhere", null]))).toBe(next);
  });

  it("keeps the heading above the copy, without a second one below it", () => {
    const prev = [node("a", [], "Today"), node("b"), node("c", [], "Tomorrow")];
    const next = [node("b", [], "Today"), node("c", [], "Tomorrow")];
    const out = withHeld(prev, next, held(["a", null]));
    expect(shape(out)).toEqual(["a✓", "b", "c"]);
    expect(out.map((n) => n.heading)).toEqual(["Today", null, "Tomorrow"]);
  });

  it("rapid completes in one date group keep one heading", () => {
    const headings = (ns: TaskNode[]) => ns.map((n) => n.heading);
    const prev = [node("a", [], "Today"), node("b"), node("c"), node("d")];
    // a completed: its copy keeps the heading.
    const afterA = withHeld(prev, [node("b", [], "Today"), node("c"), node("d")], held(["a", null]));
    expect(shape(afterA)).toEqual(["a✓", "b", "c", "d"]);
    expect(headings(afterA)).toEqual(["Today", null, null, null]);
    // b completed within the 500 ms: one heading, above a's copy.
    const next = [node("c", [], "Today"), node("d")];
    const afterB = withHeld(afterA, next, held(["a", null], ["b", null]));
    expect(shape(afterB)).toEqual(["a✓", "b✓", "c", "d"]);
    expect(headings(afterB)).toEqual(["Today", null, null, null]);
    // a released: the heading stays above b's copy.
    const released = withHeld(afterB, next, held(["b", null]));
    expect(shape(released)).toEqual(["b✓", "c", "d"]);
    expect(headings(released)).toEqual(["Today", null, null]);
  });
});

describe("HeldStore", () => {
  afterEach(() => vi.useRealTimers());
  const none: ReadonlyMap<string, Held> = new Map();

  it("a hold at the click touches no card while the task is still in its list", () => {
    const store = new HeldStore();
    const rows = nodes("a", "b");
    store.hold(item("b"), null);
    expect(store.select(idsOf(rows), idsOf(rows), none).size).toBe(0);
    // Once the list no longer has it, the card draws a copy.
    expect([...store.select(idsOf(rows), idsOf(nodes("a")), none).keys()]).toEqual(["b"]);
  });

  it("returns the card's last selection when the same holds matter", () => {
    const store = new HeldStore();
    store.hold(item("b"), null);
    const first = store.select(idsOf(nodes("a", "b")), idsOf(nodes("a")), none);
    store.hold(item("elsewhere"), null);
    expect(store.select(idsOf(nodes("a", "b")), idsOf(nodes("a")), first)).toBe(first);
  });

  it("ends the hold once an undone task is back, so a later delete brings no checked copy back", () => {
    const store = new HeldStore();
    const before = nodes("a", "b", "c");
    store.hold(item("b"), null);
    // Completed: the card draws the copy.
    let held = store.select(idsOf(before), idsOf(nodes("a", "c")), none);
    const rows = withHeld(before, nodes("a", "c"), held);
    store.seen(held, idsOf(nodes("a", "c")));
    // Undo: b is back in the list, and the card's draw ends its hold.
    held = store.select(idsOf(rows), idsOf(before), held);
    expect(withHeld(rows, before, held)).toBe(before);
    store.seen(held, idsOf(before));
    expect(store.get().has("b")).toBe(false);
    // Deleted within what was left of the 500 ms: no copy.
    const next = nodes("a", "c");
    expect(withHeld(before, next, store.select(idsOf(before), idsOf(next), none))).toBe(next);
  });

  it("releases each hold 500 ms after its click", () => {
    vi.useFakeTimers();
    const store = new HeldStore();
    store.hold(item("b"), null);
    vi.advanceTimersByTime(499);
    expect(store.get().has("b")).toBe(true);
    vi.advanceTimersByTime(1);
    expect(store.get().has("b")).toBe(false);
  });
});
