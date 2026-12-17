import { describe, expect, it } from "vitest";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { keyMove } from "./moves";

const item = (id: string, parent: string | null = null): TaskItem => ({
  id,
  title: id,
  details: "",
  list: "MyTasks",
  parent,
  when: null,
  deadline: null,
  starred: false,
  completed: false,
  completed_at: null,
  repeat: null,
  repeat_text: null,
  next: null,
});
const node = (id: string, ...subs: string[]): TaskNode => ({ task: item(id), subtasks: subs.map((s) => item(s, id)), heading: null });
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
