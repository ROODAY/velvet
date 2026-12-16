type Obj = Record<string, unknown>;

const isObj = (v: unknown): v is Obj => v !== null && typeof v === "object" && !Array.isArray(v);

/** What identifies an array's item between two answers: a task's id, a node's task, a list's key; null for anything else. */
function idOf(v: unknown): string | null {
  if (!isObj(v)) return null;
  if (typeof v.id === "string") return v.id;
  if (isObj(v.task)) return idOf(v.task);
  if (isObj(v.list)) return idOf(v.list);
  return v.key === undefined ? null : JSON.stringify(v.key);
}

/**
 * `next`, with every part that equals `prev`'s replaced by `prev`'s own object, so memoised components skip what didn't
 * change (the worker's answers are always new objects). Array items are matched by id, so one added, removed or moved
 * leaves the others as they were. Takes plain JSON data.
 */
export function reuse<T>(prev: T, next: T): T {
  if (Object.is(prev, next)) return prev;
  if (Array.isArray(prev) && Array.isArray(next)) {
    const before = new Map(prev.map((v: unknown, i) => [idOf(v) ?? i, v]));
    const out = next.map((v: unknown, i) => reuse(before.get(idOf(v) ?? i), v));
    return out.length === prev.length && out.every((v, i) => v === prev[i]) ? prev : (out as T);
  }
  if (isObj(prev) && isObj(next)) {
    const keys = Object.keys(next);
    const out = Object.fromEntries(keys.map((k) => [k, reuse(prev[k], next[k])]));
    return keys.length === Object.keys(prev).length && keys.every((k) => k in prev && out[k] === prev[k]) ? prev : (out as T);
  }
  return next;
}
