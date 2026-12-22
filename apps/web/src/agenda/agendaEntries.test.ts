import { describe, expect, it } from "vitest";
import type { AgendaRow } from "../core/generated/AgendaRow";
import type { TaskItem } from "../core/generated/TaskItem";
import { agendaEntries } from "./agendaEntries";

const task = (id: string, extra: Partial<TaskItem> = {}): TaskItem => ({
  id,
  title: id,
  details: "",
  list: "MyTasks",
  parent: null,
  when: null,
  overdue: false,
  deadline: null,
  starred: false,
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
const row = (kind: AgendaRow["kind"], day: string, t: TaskItem, parent: string | null = null): AgendaRow => ({ kind, day, task: t, list: "MyTasks", list_name: "Inbox", parent_title: parent, has_subtasks: false, open_subtasks: 0 });

describe("agendaEntries", () => {
  it("heads each day, says when Today is empty, and keeps both rows of a task", () => {
    const both = task("both", { when: { AllDay: "2026-12-20" }, deadline: "2026-12-23" });
    const sub = task("sub", { parent: "p", when: { AllDay: "2026-12-23" } });
    const out = agendaEntries({
      days: [
        { heading: "Past", rows: [row("Date", "2026-12-20", both)] },
        { heading: "Today", rows: [] },
        { heading: { On: "2026-12-23" }, rows: [row("Deadline", "2026-12-23", both), row("Date", "2026-12-23", sub, "Errands")] },
      ],
    });
    expect(out.map((e) => e.kind)).toEqual(["day", "row", "day", "note", "day", "row", "row"]);
    const keys = out.map((e) => e.key);
    expect(new Set(keys).size).toBe(keys.length);
    const rows = out.flatMap((e) => (e.kind === "row" ? [e] : []));
    expect(rows.map((r) => [r.item.id, r.deadlineRow, r.context])).toEqual([
      ["both", false, "Inbox"],
      ["both", true, "Inbox"],
      ["sub", false, "Inbox · Errands"],
    ]);
    expect(out[3]).toMatchObject({ kind: "note", text: "Nothing today" });
  });

  it("keeps the core's subtask facts on each row (Repeat and the completed count go by them)", () => {
    const parent = task("p", { when: { AllDay: "2026-12-21" } });
    const out = agendaEntries({ days: [{ heading: "Today", rows: [{ ...row("Date", "2026-12-21", parent), has_subtasks: true, open_subtasks: 2 }] }] });
    expect(out[1]).toMatchObject({ kind: "row", hasSubtasks: true, openSubtasks: 2 });
  });
});
