import type { ListKey } from "../core/generated/ListKey";

/** Stable per-device identifier for a list. */
export const listId = (key: ListKey): string => JSON.stringify(key);
