import type { Heading } from "../core/generated/Heading";
import type { TaskItem } from "../core/generated/TaskItem";
import { rowHeight } from "./rowHeight";
import type { Entry } from "./VirtualRows";

/**
 * A row of a flat card. `key` is the row's own: a task can show twice (the agenda's date and deadline rows).
 * `group`: a list's name and how many of its tasks follow (search); `day`: a date heading (the agenda); `note`: a line of
 * text, such as "Nothing today". A row's subtasks aren't shown under it, so the core says whether it has any (`hasSubtasks`,
 * completed ones too: it can't repeat) and how many completing it completes with it (`openSubtasks`).
 */
export type FlatEntry = Entry &
  (
    | { kind: "group"; name: string; count: number }
    | { kind: "day"; heading: Heading }
    | { kind: "note"; text: string }
    | { kind: "row"; item: TaskItem; context: string | null; deadlineRow?: boolean; hasSubtasks: boolean; openSubtasks: number }
  );

/** A row from the core's search hit or agenda row. */
export const flatRow = (key: string, hit: { task: TaskItem; has_subtasks: boolean; open_subtasks: number }, context: string | null, deadlineRow = false): FlatEntry => ({
  key,
  estimate: rowHeight(hit.task) + (context ? 16 : 0),
  kind: "row",
  item: hit.task,
  context,
  deadlineRow,
  hasSubtasks: hit.has_subtasks,
  openSubtasks: hit.open_subtasks,
});
