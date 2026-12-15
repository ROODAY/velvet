import { migrateStorageKey } from "../lib/migrateKey";
import { useCallback, useSyncExternalStore } from "react";

export type Prefs = {
  /** Stable string per ListKey (JSON of the key) for lists unchecked in the sidebar. */
  hiddenLists: string[];
  sidebarOpen: boolean;
  listsOpen: boolean;
  theme: "system" | "light" | "dark";
  /** Minutes after midnight for all-day reminders; null = off. */
  reminderMinutes: number | null;
  /** The "Turn on reminders" banner was dismissed on this device. */
  remindersBannerDismissed: boolean;
};

export const PREFS_KEY = "velvet.prefs";

export const defaultPrefs: Prefs = {
  hiddenLists: [],
  sidebarOpen: true,
  listsOpen: true,
  theme: "system",
  reminderMinutes: 540,
  remindersBannerDismissed: false,
};

let cachedRaw: string | null | undefined;
let cached: Prefs = defaultPrefs;
/** Set when localStorage rejects a write: the session keeps these prefs in memory. */
let memory: Prefs | null = null;

/** Takes each field from `value` when it has the right type, else the default. */
function sanitize(value: unknown): Prefs {
  const o = value !== null && typeof value === "object" ? (value as Record<string, unknown>) : {};
  const d = defaultPrefs;
  return {
    hiddenLists: Array.isArray(o.hiddenLists) && o.hiddenLists.every((x) => typeof x === "string") ? (o.hiddenLists as string[]) : d.hiddenLists,
    sidebarOpen: typeof o.sidebarOpen === "boolean" ? o.sidebarOpen : d.sidebarOpen,
    listsOpen: typeof o.listsOpen === "boolean" ? o.listsOpen : d.listsOpen,
    theme: o.theme === "system" || o.theme === "light" || o.theme === "dark" ? o.theme : d.theme,
    reminderMinutes:
      o.reminderMinutes === null || (typeof o.reminderMinutes === "number" && Number.isFinite(o.reminderMinutes)) ? o.reminderMinutes : d.reminderMinutes,
    remindersBannerDismissed: typeof o.remindersBannerDismissed === "boolean" ? o.remindersBannerDismissed : d.remindersBannerDismissed,
  };
}

function read(): Prefs {
  migrateStorageKey(PREFS_KEY, "prio.prefs");
  if (memory) return memory;
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(PREFS_KEY);
  } catch {
    // storage unavailable: defaults
  }
  if (raw === cachedRaw) return cached;
  cachedRaw = raw;
  let parsed: unknown = null;
  try {
    if (raw) parsed = JSON.parse(raw);
  } catch {
    // corrupt: defaults
  }
  cached = sanitize(parsed);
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
    memory = null;
  } catch {
    // storage unavailable or full: keep the new prefs in memory for this session
    memory = next;
  }
  for (const l of [...listeners]) l();
}

/** The current prefs, for code that runs outside React (event handlers that need the latest value). */
export const currentPrefs = (): Prefs => read();

/** Per-device preferences in localStorage, shared across components and tabs. */
export function usePrefs(): [Prefs, (patch: Partial<Prefs>) => void] {
  const prefs = useSyncExternalStore(subscribe, read);
  const set = useCallback((patch: Partial<Prefs>) => update(patch), []);
  return [prefs, set];
}
