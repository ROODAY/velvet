import type { MoveTo } from "../core/generated/MoveTo";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";

export type MoveAction = "up" | "down" | "top" | "bottom" | "indent" | "unindent";

/** Move to the top of the task's siblings. */
export const topOf = (item: TaskItem): MoveTo => ({ list: item.list, parent: item.parent, after: null });

/** A subtask becomes a task, right below its former parent. */
export const unindentOf = (item: TaskItem): MoveTo => ({ list: item.list, parent: null, after: item.parent });

/**
 * Where a keyboard move sends task `id`, from the card's open tasks in display order; null when it would not move
 * (already first, last, or a top-level task with nothing above to indent under). The core decides whether the
 * move is allowed.
 */
export function keyMove(open: TaskNode[], id: string, action: MoveAction): MoveTo | null {
  const top = open.findIndex((n) => n.task.id === id);
  const parentNode = top >= 0 ? undefined : open.find((n) => n.subtasks.some((s) => s.id === id));
  const siblings = top >= 0 ? open.map((n) => n.task) : (parentNode?.subtasks ?? []);
  const at = siblings.findIndex((s) => s.id === id);
  if (at < 0) return null;
  const item = siblings[at];
  const to = (after: string | null): MoveTo => ({ list: item.list, parent: item.parent, after });
  switch (action) {
    case "up":
      return at === 0 ? null : to(siblings[at - 2]?.id ?? null);
    case "down":
      return at === siblings.length - 1 ? null : to(siblings[at + 1].id);
    case "top":
      return at === 0 ? null : to(null);
    case "bottom":
      return at === siblings.length - 1 ? null : to(siblings[siblings.length - 1].id);
    case "unindent":
      return item.parent === null ? null : unindentOf(item);
    case "indent": {
      if (item.parent !== null || top <= 0) return null;
      const above = open[top - 1];
      return { list: item.list, parent: above.task.id, after: above.subtasks[above.subtasks.length - 1]?.id ?? null };
    }
  }
}
