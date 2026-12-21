import type { Heading } from "../core/generated/Heading";
import type { TaskItem } from "../core/generated/TaskItem";
import type { Held } from "../motion/held";
import { rowHeight } from "./rowHeight";
import type { Entry } from "./VirtualRows";

/**
 * A row of a flat card. `key` is the row's own: a task can show twice (the agenda's date and deadline rows).
 * `group`: a list's name and how many of its tasks follow (search); `day`: a date heading (the agenda); `note`: a line of
 * text, such as "Nothing today". A row's subtasks aren't shown under it, so the core says whether it has any (`hasSubtasks`,
 * completed ones too: it can't repeat) and how many completing it completes with it (`openSubtasks`). `held`: a copy of
 * a task just completed here, kept in its place for a moment (`withHeldRows`).
 */
export type FlatEntry = Entry &
  (
    | { kind: "group"; name: string; count: number }
    | { kind: "day"; heading: Heading }
    | { kind: "note"; text: string }
    | { kind: "row"; item: TaskItem; context: string | null; deadlineRow?: boolean; hasSubtasks: boolean; openSubtasks: number; held?: boolean }
  );

type Row = Extract<FlatEntry, { kind: "row" }>;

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

/**
 * `next` with the rows of held tasks that are missing from it put back where they were in `prev` (after the nearest
 * earlier entry of `prev` that is still there), as checked copies: every row of the task (the agenda's two), and rows of
 * subtasks it completed with it. A heading a copy was under comes back with it, and a note shown in the copies' place
 * ("Nothing today") waits. Meanwhile a held task's completed row (search's completed matches) and its successor are left
 * out. Returns `next` itself when nothing changes, and a copy already in `prev` keeps its object (as `withHeld`).
 */
export function withHeldRows(prev: readonly FlatEntry[], next: FlatEntry[], held: ReadonlyMap<string, Held>): FlatEntry[] {
  if (held.size === 0) return next;
  const successors = new Set<string>();
  for (const h of held.values()) if (h.successor !== null) successors.add(h.successor);
  const openNext = new Set<string>();
  for (const e of next) if (e.kind === "row" && !e.item.completed) openNext.add(e.item.id);
  const isCopy = (e: FlatEntry): e is Row =>
    e.kind === "row" && (e.held || !e.item.completed) && (held.has(e.item.id) || (e.item.parent !== null && held.has(e.item.parent))) && !openNext.has(e.item.id);
  const copied = new Set<string>();
  for (const e of prev) if (isCopy(e)) copied.add(e.item.id);
  const out = next.filter((e) => e.kind !== "row" || !(successors.has(e.item.id) || (copied.has(e.item.id) && e.item.completed)));
  if (copied.size === 0) return out.length === next.length ? next : out;

  const inOut = new Set(out.map((e) => e.key));
  /** Copies (and headings they bring back) by the key of the entry they follow (null: before the first). */
  const follow = new Map<string | null, FlatEntry[]>();
  const add = (anchor: string | null, e: FlatEntry) => {
    const list = follow.get(anchor);
    if (list) list.push(e);
    else follow.set(anchor, [e]);
  };
  let anchor: string | null = null;
  /** The heading above, missing from `out`, not yet brought back. */
  let heading: FlatEntry | null = null;
  for (const e of prev) {
    if (inOut.has(e.key)) {
      anchor = e.key;
      heading = null;
    } else if (e.kind === "group" || e.kind === "day") heading = e;
    else if (isCopy(e)) {
      if (heading) add(anchor, heading);
      heading = null;
      add(anchor, e.held ? e : { ...e, held: true, item: e.item.completed ? e.item : { ...e.item, completed: true } });
    }
  }
  const result: FlatEntry[] = [...(follow.get(null) ?? [])];
  for (const e of out) {
    // A note in the place of the rows above it that are copies now.
    if (e.kind === "note" && result.at(-1)?.kind === "row") continue;
    result.push(e, ...(follow.get(e.key) ?? []));
  }
  return result;
}
