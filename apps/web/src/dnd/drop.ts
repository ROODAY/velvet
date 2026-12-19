import { arrayMove } from "@dnd-kit/sortable";
import type { ListKey } from "../core/generated/ListKey";
import type { MoveTo } from "../core/generated/MoveTo";
import type { TaskNode } from "../core/generated/TaskNode";

export type Row = { id: string; depth: 0 | 1; parent: string | null };

/** Horizontal drag distance that changes the depth, in px. */
export const INDENT_PX = 32;

/** A card's open tasks flattened in display order. */
export function flatRows(open: TaskNode[]): Row[] {
  return open.flatMap((n): Row[] => [{ id: n.task.id, depth: 0, parent: null }, ...n.subtasks.map((s): Row => ({ id: s.id, depth: 1, parent: n.task.id }))]);
}

export type DropInput = {
  /** The target card's open rows (including the dragged one when it comes from this card). */
  rows: Row[];
  activeId: string;
  activeDepth: 0 | 1;
  list: ListKey;
  /** The row the pointer is over; null for the card itself (below its rows). */
  overId: string | null;
  sameCard: boolean;
  /** Another card only: the pointer is in the lower half of the over row. */
  below: boolean;
  /** Horizontal drag distance. */
  dx: number;
};

/**
 * Where a drop lands: below the row that ends up above the dragged one, at the depth the horizontal offset
 * asks for (when the offset is small: the dragged task's own depth, or the top level in another card). Pure presentation: whether the move is
 * allowed (repeating tasks, tasks with subtasks) is up to the core. Null when nothing changes.
 */
export function computeDrop(i: DropInput): MoveTo | null {
  const items = i.rows.filter((r) => r.parent !== i.activeId); // the dragged task's subtasks travel with it
  const rest = items.filter((r) => r.id !== i.activeId);
  let above: Row | undefined;
  if (i.sameCard) {
    const from = items.findIndex((r) => r.id === i.activeId);
    if (from < 0) return null;
    const over = i.overId === null ? items.length - 1 : items.findIndex((r) => r.id === i.overId);
    if (over < 0) return null;
    above = arrayMove(items, from, over)[over - 1];
  } else {
    let at = rest.length;
    if (i.overId !== null) {
      const over = rest.findIndex((r) => r.id === i.overId);
      if (over < 0) return null;
      at = i.below ? over + 1 : over;
    }
    above = rest[at - 1];
  }

  let depth: 0 | 1 = i.dx >= INDENT_PX ? 1 : i.dx <= -INDENT_PX || !i.sameCard ? 0 : i.activeDepth;
  if (!above) depth = 0;
  let to: MoveTo;
  if (depth === 1 && above) to = above.depth === 0 ? { list: i.list, parent: above.id, after: null } : { list: i.list, parent: above.parent, after: above.id };
  else to = { list: i.list, parent: null, after: above ? (above.parent ?? above.id) : null };

  if (i.sameCard) {
    const mine = i.rows.find((r) => r.id === i.activeId);
    if (mine) {
      const prior = i.rows.filter((r) => r.parent === mine.parent);
      const idx = prior.findIndex((r) => r.id === i.activeId);
      const currentAfter = idx > 0 ? prior[idx - 1].id : null;
      if (to.parent === mine.parent && to.after === currentAfter) return null;
    }
  }
  return to;
}
