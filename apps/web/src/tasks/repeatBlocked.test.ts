import { describe, expect, it } from "vitest";
import { repeatBlocked } from "./repeatBlocked";

const free = { isSubtask: false, hasSubtasks: false, deadline: null };

describe("repeatBlocked", () => {
  it("allows a plain task", () => expect(repeatBlocked(free)).toBeNull());
  it("blocks a subtask", () => expect(repeatBlocked({ ...free, isSubtask: true })).toBe("Subtasks can't repeat."));
  it("blocks a task with subtasks", () => expect(repeatBlocked({ ...free, hasSubtasks: true })).toBe("Tasks with subtasks can't repeat."));
  it("blocks a task with a deadline", () => expect(repeatBlocked({ ...free, deadline: "2026-12-20" })).toBe("Remove the deadline to repeat this task."));
  it("gives the subtask text first, then subtasks, then the deadline", () => {
    expect(repeatBlocked({ isSubtask: true, hasSubtasks: true, deadline: "2026-12-20" })).toBe("Subtasks can't repeat.");
    expect(repeatBlocked({ isSubtask: false, hasSubtasks: true, deadline: "2026-12-20" })).toBe("Tasks with subtasks can't repeat.");
  });
});
