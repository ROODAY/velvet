import type { ListKey } from "../core/generated/ListKey";
import { listId } from "../lib/listKey";

export type Axis = "x" | "y";
type Box = Pick<DOMRect, "left" | "right" | "top" | "bottom">;

/** The gap the pointer is in, among boxes laid out along `axis` in order: 0 before the first, `boxes.length` after the last. */
export function gapAt(boxes: Box[], axis: Axis, pos: number): number {
  return boxes.filter((b) => (axis === "x" ? (b.left + b.right) / 2 : (b.top + b.bottom) / 2) < pos).length;
}

/** Where gap `gap` is along `axis`: halfway between the boxes on either side of it, or just outside the first or last one. */
export function gapPos(boxes: Box[], axis: Axis, gap: number): number {
  const start = (b: Box) => (axis === "x" ? b.left : b.top);
  const end = (b: Box) => (axis === "x" ? b.right : b.bottom);
  if (boxes.length === 0) return 0;
  if (gap <= 0) return start(boxes[0]!) - 2;
  if (gap >= boxes.length) return end(boxes[boxes.length - 1]!) + 2;
  return (end(boxes[gap - 1]!) + start(boxes[gap]!)) / 2;
}

/**
 * The `MoveList` index (its place among the other lists, in `order`, which has every list) for dropping `list` into gap
 * `gap` among the lists shown, `shown` (in `order`'s order); null when that leaves it where it is.
 */
export function listDropIndex(order: ListKey[], shown: ListKey[], list: ListKey, gap: number): number | null {
  const id = listId(list);
  const from = shown.findIndex((k) => listId(k) === id);
  if (from < 0 || gap === from || gap === from + 1) return null;
  const rest = order.filter((k) => listId(k) !== id);
  const at = (k: ListKey) => rest.findIndex((r) => listId(r) === listId(k));
  return gap >= shown.length ? at(shown[shown.length - 1]!) + 1 : at(shown[gap]!);
}
