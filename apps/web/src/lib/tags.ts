import type { TagSummary } from "../core/generated/TagSummary";

/** A tag's name while it is typed: a # in front is dropped, and spaces become "-". The core checks the rest (`checkTag`). */
export const typedTag = (text: string): string => text.replace(/^[\s#]+/, "").replace(/-?\s+/g, "-");

/** Alphabetical, whatever the case, as the core orders a task's tags. */
export function sortTags(tags: readonly string[]): string[] {
  const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  return [...tags].sort((a, b) => order(a.toLowerCase(), b.toLowerCase()) || order(a, b));
}

/**
 * What the picker lists for the `text` typed: with none, the tags on open tasks and the task's `own`; else every tag
 * with the text in its name, the same name first (then one that differs only in case), then those that start with it.
 * `create`: no tag has exactly this name. `first`: the tag Enter means, null when it means a new one.
 */
export function pickerTags(all: readonly TagSummary[], own: readonly string[], text: string): { tags: string[]; create: boolean; first: string | null } {
  if (text === "") return { tags: sortTags([...new Set([...all.filter((t) => t.open_count > 0).map((t) => t.name), ...own])]), create: false, first: null };
  const lower = text.toLowerCase();
  const rank = (name: string) => (name === text ? 0 : name.toLowerCase() === lower ? 1 : name.toLowerCase().startsWith(lower) ? 2 : 3);
  const found = sortTags([...new Set([...all.map((t) => t.name), ...own])]).filter((name) => name.toLowerCase().includes(lower));
  const tags = found.sort((a, b) => rank(a) - rank(b)); // a stable sort
  return { tags, create: !tags.includes(text), first: tags[0] !== undefined && rank(tags[0]) < 3 ? tags[0] : null };
}
