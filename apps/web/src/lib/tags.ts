import type { TagSummary } from "../core/generated/TagSummary";

/**
 * A tag's name while it is typed: a # in front is dropped, and spaces become "-" once something follows them. One at the
 * end stays a space, for `trimEnd` to drop. The core checks the rest (`checkTag`).
 */
export const typedTag = (text: string): string => text.replace(/^[\s#]+/, "").replace(/-?\s+(?=\S)/g, "-");

/** What the question before deleting a tag says. The list shows only the open tasks, so it names the completed ones. */
export function deleteText({ open_count, total_count }: TagSummary): string {
  const done = total_count - open_count;
  const stay = total_count === 1 ? "The task stays." : "The tasks stay.";
  if (done === 0) return stay;
  const which = total_count === 1 ? "It is" : done === total_count ? "All of them are" : done === 1 ? "1 of them is" : `${done} of them are`;
  return `${which} completed. ${stay}`;
}

/** Alphabetical, whatever the case, as the core orders a task's tags. */
export function sortTags(tags: readonly string[]): string[] {
  const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  return [...tags].sort((a, b) => order(a.toLowerCase(), b.toLowerCase()) || order(a, b));
}

/**
 * What the picker lists for the `text` typed: with none, the tags on open tasks and the task's `own`; else every tag
 * with the text in its name, the same name first (then one that differs only in case), then those that start with it.
 * `create`: no tag has exactly this name.
 */
export function pickerTags(all: readonly TagSummary[], own: readonly string[], text: string): { tags: string[]; create: boolean } {
  if (text === "") return { tags: sortTags([...new Set([...all.filter((t) => t.open_count > 0).map((t) => t.name), ...own])]), create: false };
  const lower = text.toLowerCase();
  const rank = (name: string) => (name === text ? 0 : name.toLowerCase() === lower ? 1 : name.toLowerCase().startsWith(lower) ? 2 : 3);
  const found = sortTags([...new Set([...all.map((t) => t.name), ...own])]).filter((name) => name.toLowerCase().includes(lower));
  const tags = found.sort((a, b) => rank(a) - rank(b)); // a stable sort
  return { tags, create: !tags.includes(text) };
}

/** A tag renamed to `to` here on every task (`merged`: another tag had the name already), or deleted (null). */
export type TagChange = { tag: string; to: string | null; merged: boolean };

/** `tags` after the change. */
export const followChange = (tags: readonly string[], { tag, to }: TagChange): string[] => [...new Set(tags.flatMap((t) => (t !== tag ? [t] : to === null ? [] : [to])))];

/** `now` with the change undone: `before`, the tags as they were then, and what was added and taken out since. */
export function undoChange(now: readonly string[], before: readonly string[], change: TagChange): string[] {
  const { tag, to, merged } = change;
  const after = followChange(before, change);
  const removed = after.filter((t) => !now.includes(t));
  const added = now.filter((t) => !after.includes(t)).map((t) => (!merged && t === to ? tag : t));
  return [...new Set([...before.filter((t) => !removed.includes(t === tag && to !== null ? to : t)), ...added])];
}
