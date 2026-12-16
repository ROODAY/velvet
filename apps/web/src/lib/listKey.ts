import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";

/** A list as menus show it: without its count, which changes with every task. */
export type ListName = Pick<ListSummary, "key" | "name">;

/** Stable per-device identifier for a list. */
export const listId = (key: ListKey): string => JSON.stringify(key);
