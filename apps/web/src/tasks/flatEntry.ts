import type { Heading } from "../core/generated/Heading";
import type { TaskItem } from "../core/generated/TaskItem";
import { rowHeight } from "./rowHeight";
import type { Entry } from "./VirtualRows";

/**
 * A row of a flat card. `key` is the row's own: a task can show twice (the agenda's date and deadline rows).
 * `group`: a list's name and how many of its tasks follow (search); `day`: a date heading (the agenda); `note`: a line of
 * text, such as "Nothing today".
 */
export type FlatEntry = Entry &
  (
    | { kind: "group"; name: string; count: number }
    | { kind: "day"; heading: Heading }
    | { kind: "note"; text: string }
    | { kind: "row"; item: TaskItem; context: string | null; deadlineRow?: boolean }
  );

export const flatRow = (key: string, item: TaskItem, context: string | null, deadlineRow = false): FlatEntry => ({ key, estimate: rowHeight(item) + (context ? 16 : 0), kind: "row", item, context, deadlineRow });
