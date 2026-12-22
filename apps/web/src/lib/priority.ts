/** Velvet's priorities as Taskwarrior stores them, the highest first, with their names. */
export const PRIORITIES: readonly [string, string][] = [
  ["H", "High"],
  ["M", "Medium"],
  ["L", "Low"],
];

const LABELS = new Map(PRIORITIES);

/** One of the user's own, from Taskwarrior: Velvet shows it and doesn't set it. */
export const isOwnPriority = (p: string): boolean => !LABELS.has(p);

/** High, Medium or Low; one of the user's own is its own text; none is "No priority". */
export const priorityLabel = (p: string | null): string => (p === null ? "No priority" : (LABELS.get(p) ?? p));
