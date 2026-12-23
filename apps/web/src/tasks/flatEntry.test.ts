import { describe, expect, it } from "vitest";
import type { TaskItem } from "../core/generated/TaskItem";
import type { Held } from "../motion/held";
import { type FlatEntry, flatRow, withEditedRow, withHeldRows } from "./flatEntry";

const item = (id: string, extra: Partial<TaskItem> = {}): TaskItem => ({
  id,
  title: id,
  details: "",
  list: "MyTasks",
  parent: null,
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
  ...extra,
});
const row = (id: string, key = id, extra: Partial<TaskItem> = {}) => flatRow(key, { task: item(id, extra), has_subtasks: false, open_subtasks: 0 }, null);
const group = (name: string): FlatEntry => ({ key: `group:${name}`, estimate: 40, kind: "group", name, count: 1 });
const note = (text: string): FlatEntry => ({ key: `note:${text}`, estimate: 36, kind: "note", text });
const held = (...entries: [string, string | null][]) => new Map<string, Held>(entries.map(([id, successor]) => [id, { item: item(id), until: 0, successor }]));
/** Each entry as its key, a held copy marked "✓". */
const shape = (es: FlatEntry[]) => es.map((e) => (e.kind === "row" && e.held ? `${e.key}✓` : e.key));

describe("withHeldRows", () => {
  it("returns next itself when nothing is held", () => {
    const next = [row("a")];
    expect(withHeldRows([row("a"), row("b")], next, new Map())).toBe(next);
  });

  it("puts a held row back at its old place as a checked copy", () => {
    const out = withHeldRows([row("a"), row("b"), row("c")], [row("a"), row("c")], held(["b", null]));
    expect(shape(out)).toEqual(["a", "b✓", "c"]);
    const copy = out[1] as Extract<FlatEntry, { kind: "row" }>;
    expect(copy.item.completed).toBe(true);
  });

  it("keeps both rows of a task together (the agenda's date and deadline rows)", () => {
    const prev = [row("x", "date:x"), row("a"), row("x", "deadline:x")];
    expect(shape(withHeldRows(prev, [row("a")], held(["x", null])))).toEqual(["date:x✓", "a", "deadline:x✓"]);
  });

  it("brings back the heading a copy was under, and drops a note shown in its place", () => {
    const prev = [group("Home"), row("b"), group("Work"), row("w")];
    expect(shape(withHeldRows(prev, [group("Work"), row("w")], held(["b", null])))).toEqual(["group:Home", "b✓", "group:Work", "w"]);
    expect(shape(withHeldRows([group("Today"), row("t")], [group("Today"), note("Nothing today")], held(["t", null])))).toEqual(["group:Today", "t✓"]);
  });

  it("holds a held parent's subtasks shown as rows of their own", () => {
    const prev = [row("p"), row("s", "s", { parent: "p" }), row("a")];
    expect(shape(withHeldRows(prev, [row("a")], held(["p", null])))).toEqual(["p✓", "s✓", "a"]);
  });

  it("hides the completed row of a held task, and a successor, until the hold ends", () => {
    const prev = [row("a"), row("b")];
    const next = [row("a"), row("n"), row("b", "b", { completed: true })];
    expect(shape(withHeldRows(prev, next, held(["b", "n"])))).toEqual(["a", "b✓"]);
  });

  it("doesn't copy a held task that is back (an undo)", () => {
    const next = [row("a"), row("b")];
    expect(withHeldRows([row("a"), row("b")], next, held(["b", null]))).toBe(next);
  });

  it("keeps a copy's object from one merge to the next", () => {
    const h = held(["b", null]);
    const once = withHeldRows([row("a"), row("b")], [row("a")], h);
    const twice = withHeldRows(once, [row("a")], h);
    expect(twice[1]).toBe(once[1]);
  });
});

describe("withEditedRow", () => {
  const prev = [group("A"), row("a"), row("b"), group("B"), row("c")];
  it("returns next itself while the row is there, and when none is edited", () => {
    const next = [group("A"), row("b")];
    expect(withEditedRow(prev, next, "b")).toBe(next);
    expect(withEditedRow(prev, next, null)).toBe(next);
  });
  it("puts the row back where it was, not as a checked copy", () => {
    expect(shape(withEditedRow(prev, [group("A"), row("a"), group("B"), row("c")], "b"))).toEqual(["group:A", "a", "b", "group:B", "c"]);
  });
  it("brings back the heading it was under", () => {
    expect(shape(withEditedRow(prev, [group("A"), row("a")], "c"))).toEqual(["group:A", "a", "group:B", "c"]);
    expect(shape(withEditedRow(prev, [group("B"), row("c")], "b"))).toEqual(["group:A", "b", "group:B", "c"]);
    expect(shape(withEditedRow(prev, [], "b"))).toEqual(["group:A", "b"]);
  });
  it("goes by the row, not its task, and stands in for a note", () => {
    expect(shape(withEditedRow([row("x", "date:x"), row("x", "deadline:x")], [row("x", "deadline:x")], "date:x"))).toEqual(["date:x", "deadline:x"]);
    expect(shape(withEditedRow([group("Today"), row("a")], [group("Today"), note("none")], "a"))).toEqual(["group:Today", "a"]);
  });
});

describe("withEditedRow, the task in a new place", () => {
  it("shows the edited row only where it was, without the heading of its new place", () => {
    const prev = [group("Home"), row("a", "home:a"), row("b", "home:b")];
    const next = [group("Home"), row("b", "home:b"), group("Work"), row("a", "work:a")];
    expect(shape(withEditedRow(prev, next, "home:a"))).toEqual(["group:Home", "home:a", "home:b"]);
  });

  it("keeps a new heading with other tasks under it, and the task's other row", () => {
    const prev = [group("Mon"), row("a", "date:a"), group("Fri"), row("a", "deadline:a")];
    const next = [group("Tue"), row("a", "date2:a"), row("c"), group("Fri"), row("a", "deadline:a")];
    expect(shape(withEditedRow(prev, next, "date:a"))).toEqual(["group:Mon", "date:a", "group:Tue", "c", "group:Fri", "deadline:a"]);
  });
});
