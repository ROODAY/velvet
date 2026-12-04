import { pruneShown, type ShownMap } from "./scheduler";

export const SHOWN_KEY = "prio.shown";

/** The shown keys (pruned), from localStorage; empty when storage is unavailable or corrupt. */
export function loadShown(nowMs: number): ShownMap {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(SHOWN_KEY) ?? "{}");
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const ok = Object.entries(parsed).filter((e): e is [string, number] => typeof e[1] === "number" && Number.isFinite(e[1]));
    return pruneShown(Object.fromEntries(ok), nowMs);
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
