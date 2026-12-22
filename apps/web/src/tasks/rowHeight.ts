import type { TaskItem } from "../core/generated/TaskItem";

/** Whether an open task has a line under its title: priority, date, deadline, tags. */
export const hasLine = (t: TaskItem): boolean => t.priority !== null || t.when !== null || t.deadline !== null || t.tags.length > 0;

/**
 * About how tall a task's row is (px), from what it shows: for the scroll bar, until the row is drawn and measured. A
 * title is taken to fit on one line, since how many it needs depends on the card's width.
 */
export function rowHeight(t: TaskItem): number {
  const details = t.details === "" ? 0 : t.details.length > 90 ? 36 : 18;
  const label = t.completed && t.completed_at !== null ? 18 : 0;
  const chips = (t.completed ? t.next !== null : hasLine(t)) ? 28 : 0;
  // The buttons are 30 px, the padding around it all 12.
  return Math.max(30, 20 + details + label + chips) + 12;
}
