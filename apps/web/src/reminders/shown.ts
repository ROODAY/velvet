import { migrateStorageKey } from "../lib/migrateKey";
import type { ShownMap } from "./scheduler";

export const SHOWN_KEY = "velvet.shown";

/** The shown keys from localStorage (pruning is the core's job); empty when storage is unavailable or corrupt. */
export function loadShown(): ShownMap {
  migrateStorageKey(SHOWN_KEY, "prio.shown");
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(SHOWN_KEY) ?? "{}");
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const ok = Object.entries(parsed).filter((e): e is [string, number] => Number.isSafeInteger(e[1]));
    return Object.fromEntries(ok);
  } catch {
    return {};
  }
}

export function saveShown(shown: ShownMap): void {
  try {
    localStorage.setItem(SHOWN_KEY, JSON.stringify(shown));
  } catch {
    // storage unavailable or full: a reminder may show again after a reload
  }
}
