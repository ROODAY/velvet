import type { ListKey } from "../core/generated/ListKey";
import type { ListView } from "../core/generated/ListView";
import type { MoveTo } from "../core/generated/MoveTo";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { listId } from "./listKey";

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

/** `items` with `item` right after the one with id `after` (first for null); null when `after` isn't there. */
function insertAfter<T>(items: T[], item: T, after: string | null, idOf: (t: T) => string): T[] | null {
  const at = after === null ? 0 : items.findIndex((t) => idOf(t) === after) + 1;
  return after !== null && at === 0 ? null : [...items.slice(0, at), item, ...items.slice(at)];
}

const nodeId = (n: TaskNode) => n.task.id;
const itemId = (t: TaskItem) => t.id;

/**
 * `views` with task `id` shown where `to` puts it, for the time until the core's own views have the move. It only places
 * the task: whether the move is allowed, and where a sorted list really shows it, is up to the core. `views` itself when
 * the task is already there, or can't be placed (it, or the task it goes after, is gone). What doesn't change keeps its
 * object. A task sent to a list that isn't shown just leaves.
 */
export function applyMove(views: ListView[], id: string, to: MoveTo): ListView[] {
  const from = views.find((v) => v.open.some((n) => n.task.id === id || n.subtasks.some((s) => s.id === id)));
  if (!from || to.parent === id || to.after === id) return views;
  const node = from.open.find((n) => n.task.id === id);
  const parent = node ? null : from.open.find((n) => n.subtasks.some((s) => s.id === id))!;
  const task = node?.task ?? parent!.subtasks.find((s) => s.id === id)!;
  // The core refuses this one: a subtask has no subtasks.
  if (to.parent !== null && node && node.subtasks.length > 0) return views;

  const target = listId(to.list);
  if (listId(from.list.key) === target && task.parent === to.parent) {
    const siblings = parent ? parent.subtasks.map(itemId) : from.open.map(nodeId);
    if ((siblings[siblings.indexOf(id) - 1] ?? null) === to.after) return views;
  }

  const moved: TaskItem = { ...task, list: to.list, parent: to.parent };
  let placed = !views.some((v) => listId(v.list.key) === target);
  const next = views.map((v) => {
    let open = v.open;
    if (v === from)
      open = parent
        ? open.map((n) => (n === parent ? { ...n, subtasks: n.subtasks.filter((s) => s.id !== id) } : n))
        : open.flatMap((n, i) => {
            if (n === node) return [];
            // A date group's heading stays when its first task leaves.
            return [i > 0 && open[i - 1] === node && node!.heading !== null && n.heading === null ? { ...n, heading: node!.heading } : n];
          });
    if (listId(v.list.key) === target) {
      if (to.parent === null) {
        const subtasks = node?.subtasks.map((s) => ({ ...s, list: to.list })) ?? [];
        const into = insertAfter(open, { task: moved, subtasks, open_subtasks: node?.open_subtasks ?? 0, has_subtasks: node?.has_subtasks ?? false, heading: null }, to.after, nodeId);
        if (into) [open, placed] = [into, true];
      } else {
        open = open.map((n) => {
          const into = n.task.id === to.parent ? insertAfter(n.subtasks, moved, to.after, itemId) : null;
          if (!into) return n;
          placed = true;
          return { ...n, subtasks: into };
        });
      }
    }
    return open === v.open ? v : { ...v, open };
  });
  return placed ? next : views;
}

/** `order` with `list` moved to `toIndex`, as the core does it. */
export function moveKey(order: ListKey[], list: ListKey, toIndex: number): ListKey[] {
  const rest = order.filter((k) => listId(k) !== listId(list));
  return [...rest.slice(0, toIndex), list, ...rest.slice(toIndex)];
}

/** `views` in `order` (every list's key, those not shown too); `views` itself when they already are. */
export function inOrder(views: ListView[], order: ListKey[]): ListView[] {
  const at = new Map(order.map((k, i) => [listId(k), i]));
  const place = (v: ListView) => at.get(listId(v.list.key)) ?? order.length;
  const next = [...views].sort((a, b) => place(a) - place(b));
  return next.every((v, i) => v === views[i]) ? views : next;
}
