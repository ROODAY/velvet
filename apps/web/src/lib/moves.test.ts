import { describe, expect, it } from "vitest";
import type { ListView } from "../core/generated/ListView";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { applyMove, inOrder, keyMove, moveKey } from "./moves";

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
const node = (id: string, ...subs: string[]): TaskNode => ({ task: item(id), subtasks: subs.map((s) => item(s, id)), open_subtasks: subs.length, has_subtasks: subs.length > 0, heading: null });
const open = [node("a"), node("b", "b1", "b2"), node("c"), node("d")];

describe("keyMove", () => {
  it("moves top-level tasks past whole families", () => {
    expect(keyMove(open, "c", "up")).toEqual({ list: "MyTasks", parent: null, after: "a" });
    expect(keyMove(open, "b", "up")).toEqual({ list: "MyTasks", parent: null, after: null });
    expect(keyMove(open, "b", "down")).toEqual({ list: "MyTasks", parent: null, after: "c" });
    expect(keyMove(open, "a", "up")).toBeNull();
    expect(keyMove(open, "d", "down")).toBeNull();
  });
  it("moves to the top and bottom among siblings", () => {
    expect(keyMove(open, "c", "top")).toEqual({ list: "MyTasks", parent: null, after: null });
    expect(keyMove(open, "a", "bottom")).toEqual({ list: "MyTasks", parent: null, after: "d" });
    expect(keyMove(open, "a", "top")).toBeNull();
    expect(keyMove(open, "d", "bottom")).toBeNull();
  });
  it("moves subtasks within their parent", () => {
    expect(keyMove(open, "b2", "up")).toEqual({ list: "MyTasks", parent: "b", after: null });
    expect(keyMove(open, "b1", "down")).toEqual({ list: "MyTasks", parent: "b", after: "b2" });
    expect(keyMove(open, "b1", "up")).toBeNull();
    expect(keyMove(open, "b2", "bottom")).toBeNull();
  });
  it("indents under the task above, after its last subtask", () => {
    expect(keyMove(open, "c", "indent")).toEqual({ list: "MyTasks", parent: "b", after: "b2" });
    expect(keyMove(open, "b", "indent")).toEqual({ list: "MyTasks", parent: "a", after: null });
    expect(keyMove(open, "a", "indent")).toBeNull();
    expect(keyMove(open, "b1", "indent")).toBeNull();
  });
  it("unindents a subtask below its parent", () => {
    expect(keyMove(open, "b1", "unindent")).toEqual({ list: "MyTasks", parent: null, after: "b" });
    expect(keyMove(open, "c", "unindent")).toBeNull();
  });
  it("ignores unknown ids", () => {
    expect(keyMove(open, "zz", "up")).toBeNull();
  });
});

const errands = { Named: "Errands" };
const view = (key: ListView["list"]["key"], nodes: TaskNode[]): ListView => ({ list: { key, name: "", sort: "MyOrder", open_count: nodes.length }, open: nodes, completed: [] });
const away = (n: TaskNode): TaskNode => ({ ...n, task: { ...n.task, list: errands }, subtasks: n.subtasks.map((s) => ({ ...s, list: errands })) });
const board = [view("MyTasks", open), view(errands, [away(node("x")), away(node("y", "y1"))])];
/** The board as text: "a b(b1 b2) | x". */
const shape = (vs: ListView[]) => vs.map((v) => v.open.map((n) => n.task.id + (n.subtasks.length > 0 ? `(${n.subtasks.map((s) => s.id).join(" ")})` : "")).join(" ")).join(" | ");

describe("applyMove", () => {
  it("moves a task with its subtasks within its list", () => {
    expect(shape(applyMove(board, "b", { list: "MyTasks", parent: null, after: "d" }))).toBe("a c d b(b1 b2) | x y(y1)");
    expect(shape(applyMove(board, "d", { list: "MyTasks", parent: null, after: null }))).toBe("d a b(b1 b2) c | x y(y1)");
  });

  it("moves a task and its subtasks to another list", () => {
    const next = applyMove(board, "b", { list: errands, parent: null, after: "x" });
    expect(shape(next)).toBe("a c d | x b(b1 b2) y(y1)");
    const b = next[1].open[1];
    expect([b.task.list, ...b.subtasks.map((s) => s.list)]).toEqual([errands, errands, errands]);
  });

  it("indents, unindents and reorders subtasks", () => {
    const indented = applyMove(board, "c", { list: "MyTasks", parent: "b", after: "b1" });
    expect(shape(indented)).toBe("a b(b1 c b2) d | x y(y1)");
    expect(indented[0].open[1].subtasks[1].parent).toBe("b");
    const unindented = applyMove(board, "b1", { list: "MyTasks", parent: null, after: "b" });
    expect(shape(unindented)).toBe("a b(b2) b1 c d | x y(y1)");
    expect(unindented[0].open[2].task.parent).toBeNull();
    expect(shape(applyMove(board, "b1", { list: "MyTasks", parent: "b", after: "b2" }))).toBe("a b(b2 b1) c d | x y(y1)");
    expect(shape(applyMove(board, "b1", { list: errands, parent: "y", after: null }))).toBe("a b(b2) c d | x y(b1 y1)");
  });

  it("changes nothing once the views have the move", () => {
    const to = { list: errands, parent: null, after: "x" };
    const landed = applyMove(board, "b", to);
    expect(applyMove(landed, "b", to)).toBe(landed);
    expect(applyMove(board, "b2", { list: "MyTasks", parent: "b", after: "b1" })).toBe(board);
  });

  it("leaves the views alone when the task, its neighbour or its parent is gone, or the core would refuse", () => {
    expect(applyMove(board, "gone", { list: "MyTasks", parent: null, after: null })).toBe(board);
    expect(applyMove(board, "a", { list: "MyTasks", parent: null, after: "gone" })).toBe(board);
    expect(applyMove(board, "a", { list: "MyTasks", parent: "gone", after: null })).toBe(board);
    expect(applyMove(board, "b", { list: "MyTasks", parent: "a", after: null })).toBe(board);
  });

  it("keeps the objects of what didn't change", () => {
    const next = applyMove(board, "a", { list: "MyTasks", parent: null, after: "c" });
    expect(next[1]).toBe(board[1]);
    expect(next[0].open[0]).toBe(open[1]);
  });

  it("takes the task away when its new list isn't shown", () => {
    expect(shape(applyMove(board, "a", { list: { Named: "Hidden" }, parent: null, after: null }))).toBe("b(b1 b2) c d | x y(y1)");
  });

  it("keeps a date group's heading when its first task leaves", () => {
    const dated = [view("MyTasks", [{ ...node("a"), heading: "Today" }, node("b"), { ...node("c"), heading: "Tomorrow" }]), board[1]];
    const headings = (id: string) => applyMove(dated, id, { list: errands, parent: null, after: null })[0].open.map((n) => n.heading);
    expect(headings("a")).toEqual(["Today", "Tomorrow"]);
    expect(headings("c")).toEqual(["Today", null]);
  });
});

describe("moveKey and inOrder", () => {
  it("orders the shown lists by the whole order, hidden lists included", () => {
    const order = ["MyTasks" as const, { Named: "Hidden" }, errands];
    expect(moveKey(order, "MyTasks", 2)).toEqual([{ Named: "Hidden" }, errands, "MyTasks"]);
    expect(inOrder(board, moveKey(order, errands, 0))).toEqual([board[1], board[0]]);
    expect(inOrder(board, moveKey(order, errands, 1))).toBe(board);
  });
});
