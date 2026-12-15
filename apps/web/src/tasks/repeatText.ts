import type { TaskItem } from "../core/generated/TaskItem";

/**
 * The read-only line for a repeat Velvet can't show as its own rule (Taskwarrior's `every monday`),
 * or null when there is none (the task has no such repeat, or `repeat` carries it).
 */
export function repeatLine(t: Pick<TaskItem, "repeat" | "repeat_text">): string | null {
  return t.repeat === null && t.repeat_text !== null ? `Repeats: ${t.repeat_text}` : null;
}
