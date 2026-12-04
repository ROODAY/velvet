import { useCallback, useSyncExternalStore } from "react";

export type Prefs = {
  /** Stable string per ListKey (JSON of the key) for lists unchecked in the sidebar. */
  hiddenLists: string[];
  sidebarOpen: boolean;
  listsOpen: boolean;
  theme: "system" | "light" | "dark";
  /** Minutes after midnight for all-day reminders; null = off. */
  reminderMinutes: number | null;
};

export const PREFS_KEY = "prio.prefs";

export const defaultPrefs: Prefs = {
  hiddenLists: [],
  sidebarOpen: true,
  listsOpen: true,
  theme: "system",
  reminderMinutes: 540,
};

let cachedRaw: string | null | undefined;
let cached: Prefs = defaultPrefs;

function read(): Prefs {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(PREFS_KEY);
  } catch {
    // storage unavailable: defaults
  }
  if (raw === cachedRaw) return cached;
  cachedRaw = raw;
  let parsed: Partial<Prefs> = {};
  try {
    if (raw) parsed = JSON.parse(raw) as Partial<Prefs>;
  } catch {
    // corrupt: defaults
  }
  cached = { ...defaultPrefs, ...parsed };
  return cached;
}

const listeners = new Set<() => void>();

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  const onStorage = (e: StorageEvent) => {
    if (e.key === PREFS_KEY || e.key === null) cb();
  };
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(cb);
    window.removeEventListener("storage", onStorage);
  };
}

function update(patch: Partial<Prefs>) {
  const next = { ...read(), ...patch };
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(next));
  } catch {
    // storage unavailable: keep in memory only
    cachedRaw = undefined;
    cached = next;
  }
  for (const l of [...listeners]) l();
}

/** Per-device preferences in localStorage, shared across components and tabs. */
export function usePrefs(): [Prefs, (patch: Partial<Prefs>) => void] {
  const prefs = useSyncExternalStore(subscribe, read);
  const set = useCallback((patch: Partial<Prefs>) => update(patch), []);
  return [prefs, set];
}
