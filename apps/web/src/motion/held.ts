import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { MOTION, reducedMotion } from "../lib/motion";

/** A task completed here, kept on screen until `until` (ms, `Date.now()`); `successor` is its next occurrence, hidden meanwhile. */
export type Held = { item: TaskItem; until: number; successor: string | null };

const done = (t: TaskItem): TaskItem => (t.completed ? t : { ...t, completed: true });
const sameHeading = (a: TaskNode["heading"], b: TaskNode["heading"]) => a !== null && b !== null && JSON.stringify(a) === JSON.stringify(b);

/**
 * `next` with each held task that is missing from it put back where it was in `prev` (after the nearest earlier row of
 * `prev` that is still there), marked completed; successors of held tasks removed. A held task present in `next` (undo)
 * is not duplicated. A held top-level task comes back with the subtasks it had in `prev`. Date headings stay one per
 * group, above its first row (a copy's or not). Returns `next` itself when nothing changes, and a copy already in
 * `prev` keeps its object.
 */
export function withHeld(prev: TaskNode[], next: TaskNode[], held: ReadonlyMap<string, Held>): TaskNode[] {
  if (held.size === 0) return next;
  const successors = new Set<string>();
  for (const h of held.values()) if (h.successor !== null) successors.add(h.successor);
  const inNext = new Set<string>();
  for (const n of next) {
    inNext.add(n.task.id);
    for (const s of n.subtasks) inNext.add(s.id);
  }
  const missing = (id: string) => held.has(id) && !inNext.has(id);
  const wanted = prev.some((n) => missing(n.task.id) || n.subtasks.some((s) => missing(s.id)));
  const hides = [...successors].some((id) => inNext.has(id));
  if (!wanted && !hides) return next;

  let out = next;
  if (hides)
    out = next
      .filter((n) => !successors.has(n.task.id))
      .map((n) => (n.subtasks.some((s) => successors.has(s.id)) ? { ...n, subtasks: n.subtasks.filter((s) => !successors.has(s.id)) } : n));
  if (!wanted) return out;
  // Top-level copies, in `prev`'s order, each after the nearest earlier row of `prev` that is in the result. Looked up
  // by id, then put in with one pass over the rows.
  const inOut = new Set(out.map((n) => n.task.id));
  /** Copies by the id of the row they follow (null: before the first). */
  const follow = new Map<string | null, TaskNode[]>();
  /** Each copy's date group: the nearest heading at or above it in `prev`. */
  const group = new Map<TaskNode, TaskNode["heading"]>();
  let anchor: string | null = null;
  let heading: TaskNode["heading"] = null;
  for (const p of prev) {
    if (p.heading !== null) heading = p.heading;
    if (inOut.has(p.task.id)) {
      anchor = p.task.id;
      continue;
    }
    if (!missing(p.task.id)) continue;
    const subtasks = p.subtasks.filter((s) => !inNext.has(s.id));
    const copy: TaskNode =
      p.task.completed && subtasks.length === p.subtasks.length && subtasks.every((s) => s.completed) ? p : { ...p, task: done(p.task), subtasks: subtasks.map(done) };
    group.set(copy, heading);
    const list = follow.get(anchor);
    if (list) list.push(copy);
    else follow.set(anchor, [copy]);
  }
  // Rows still shown whose held subtasks go back under them.
  const parents = new Map<string, TaskNode>();
  for (const p of prev) if (inNext.has(p.task.id) && p.subtasks.some((s) => missing(s.id))) parents.set(p.task.id, p);

  // One heading per date group, above its first row: a copy carries its group's heading, and a heading already shown
  // above (a copy took it over, or a row of `next` that the copies now come before) is dropped.
  const result: TaskNode[] = [];
  const shown = new Set<string>();
  const push = (n: TaskNode, h: TaskNode["heading"]) => {
    const key = h === null ? null : JSON.stringify(h);
    const want = key !== null && !shown.has(key) ? h : null;
    if (key !== null) shown.add(key);
    result.push(want === n.heading || sameHeading(want, n.heading) ? n : { ...n, heading: want });
  };
  for (const c of follow.get(null) ?? []) push(c, group.get(c) ?? null);
  for (const n of out) {
    const p = parents.get(n.task.id);
    push(p ? withSubtasks(n, p, missing) : n, n.heading);
    for (const c of follow.get(n.task.id) ?? []) push(c, group.get(c) ?? null);
  }
  return result;
}

/** `n` with the subtasks of `p` that are `missing` put back, each after the nearest earlier subtask still there. */
function withSubtasks(n: TaskNode, p: TaskNode, missing: (id: string) => boolean): TaskNode {
  const subtasks = [...n.subtasks];
  let after = -1;
  for (const s of p.subtasks) {
    const i = subtasks.findIndex((x) => x.id === s.id);
    if (i >= 0) after = i;
    else if (missing(s.id)) subtasks.splice(++after, 0, done(s));
  }
  return { ...n, subtasks };
}

/**
 * `held` with the task being edited (`id`), as `rows` has it: its row stays where it was when it leaves the list. A
 * subtask can only show under its parent, so the parent stays with it.
 */
export function withEdited(held: ReadonlyMap<string, Held>, rows: readonly TaskNode[], id: string | null): ReadonlyMap<string, Held> {
  const node = id === null ? undefined : rows.find((n) => n.task.id === id || n.subtasks.some((s) => s.id === id));
  if (!node) return held;
  const out = new Map(held);
  for (const item of [node.task, ...node.subtasks]) if (item === node.task || item.id === id) out.set(item.id, { item, until: 0, successor: null });
  return out;
}

const NONE: ReadonlyMap<string, Held> = new Map();

/**
 * The board's holds, outside React state so that a card is drawn again only when a hold touches its rows
 * (`select`, read through `useSyncExternalStore`), not on every hold that starts or ends.
 */
export class HeldStore {
  private map: ReadonlyMap<string, Held> = NONE;
  /** Held tasks some card has drawn as a copy: one seen in a list again after that is back (an undo), and its hold ends. */
  private gone = new Set<string>();
  private listeners = new Set<() => void>();
  /**
   * Each card's last rows (with its copies), by card id, so a card drawn anew during a hold (the other page of the board)
   * still knows where a held task was.
   */
  readonly lastRows = new Map<string, TaskNode[]>();

  get = (): ReadonlyMap<string, Held> => this.map;

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  private set(map: ReadonlyMap<string, Held>) {
    this.map = map.size === 0 ? NONE : map;
    for (const fn of this.listeners) fn();
  }

  /**
   * Keeps `item` on screen for `MOTION.hold` from now. Call with `successor` null at the click; once the `Complete`
   * command answers, call again with its successor, which adds it to the hold already running (its timing unchanged).
   * Does nothing with reduced motion.
   */
  hold = (item: TaskItem, successor: string | null): void => {
    if (reducedMotion()) return;
    if (successor !== null) {
      const cur = this.map.get(item.id);
      if (cur) this.set(new Map(this.map).set(item.id, { ...cur, successor }));
      return;
    }
    const until = Date.now() + MOTION.hold;
    const entry: Held = { item, until, successor: null };
    this.gone.delete(item.id);
    this.set(new Map(this.map).set(item.id, entry));
    // Only this hold's end: completing the task again (after an undo) starts a hold of its own.
    setTimeout(() => {
      if (this.map.get(item.id)?.until === until) this.release(item.id);
    }, MOTION.hold);
  };

  release = (id: string): void => {
    this.gone.delete(id);
    if (!this.map.has(id)) return;
    const out = new Map(this.map);
    out.delete(id);
    this.set(out);
  };

  /**
   * The holds that matter to a card whose rows were `prevIds` and whose open tasks are now `openIds`: a held task it
   * showed that is missing from `openIds` (it draws a copy), one it drew as a copy that is back in `openIds` (to
   * release), and one whose successor is in `openIds` (to hide). `prev` is the last result, returned again when the
   * same holds matter, so the card isn't drawn again.
   */
  select(prevIds: ReadonlySet<string>, openIds: ReadonlySet<string>, prev: ReadonlyMap<string, Held>): ReadonlyMap<string, Held> {
    let out: Map<string, Held> | null = null;
    for (const [id, h] of this.map)
      if ((prevIds.has(id) && !openIds.has(id)) || (this.gone.has(id) && openIds.has(id)) || (h.successor !== null && openIds.has(h.successor))) (out ??= new Map()).set(id, h);
    if (!out) return NONE;
    if (out.size === prev.size && [...out].every(([id, h]) => prev.get(id) === h)) return prev;
    return out;
  }

  /**
   * After a card's draw: a held task missing from its open tasks was drawn as a copy; one of those back among them
   * (an undo) ends its hold, so a later delete or move doesn't bring a checked copy back.
   */
  seen(held: ReadonlyMap<string, Held>, openIds: ReadonlySet<string>): void {
    for (const id of held.keys()) {
      if (!openIds.has(id)) this.gone.add(id);
      else if (this.gone.has(id)) this.release(id);
    }
  }
}

/** Every task id among `nodes`, subtasks included. */
export function idsOf(nodes: readonly TaskNode[]): Set<string> {
  const ids = new Set<string>();
  for (const n of nodes) {
    ids.add(n.task.id);
    for (const s of n.subtasks) ids.add(s.id);
  }
  return ids;
}
