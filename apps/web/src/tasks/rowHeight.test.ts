import { describe, expect, it } from "vitest";
import type { TaskItem } from "../core/generated/TaskItem";
import { rowHeight } from "./rowHeight";

const item = (extra: Partial<TaskItem> = {}): TaskItem => ({
  id: "a", title: "a", details: "", when: null, deadline: null, repeat: null, repeat_text: null, starred: false, completed: false, completed_at: null,
  list: "MyTasks", parent: null, overdue: false, next: null, nag: null, priority: null, tags: [], created: null, ...extra,
});

describe("rowHeight", () => {
  it("counts the line under the title for a priority or a tag, as for a date", () => {
    const plain = rowHeight(item());
    const dated = rowHeight(item({ when: { AllDay: "2027-01-01" } }));
    expect(dated).toBeGreaterThan(plain);
    expect(rowHeight(item({ priority: "H" }))).toBe(dated);
    expect(rowHeight(item({ tags: ["errand"] }))).toBe(dated);
  });
  it("leaves it out of a completed task, which doesn't show it", () => {
    const done = { completed: true, completed_at: "2027-01-01T00:00:00Z" };
    expect(rowHeight(item({ ...done, priority: "H", tags: ["errand"] }))).toBe(rowHeight(item(done)));
  });
});
