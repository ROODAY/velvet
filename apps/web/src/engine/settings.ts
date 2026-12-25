// The worker's settings store: IndexedDB `velvet-settings`, object store `kv`, one value per name. Only the worker
// reads it: the session token and the encryption key never leave the worker this way.

import type { WaitingEdit } from "./waitingEdits";

/** The account this device signs in to (never the token or the key). */
/** `keyFormat` is always 2: a record with another (Velvet 0.4 and older kept 1 too) reads as no account. */
export type AccountRecord = { email: string; clientId: string; keyFormat: 2 };

/** The core's `PendingKey` JSON: a key rotation's new key, kept until its commit's outcome is known. */
export type PendingKey = { client_id: string; old_client_id: string; key: string };

export type SettingsMap = {
  /** The account's server, normalized (`https://host/sync`). */
  server: string;
  /** The device session's token. Stored last on sign-in. */
  session: string;
  account: AccountRecord;
  /** The raw (43-character) encryption key. */
  encryptionKey: string;
  /** The client id this replica last synced with. */
  lastClientId: string;
  /** The account (server uid) and email this device last signed in to; plain sign-out keeps them. */
  lastUid: string;
  lastEmail: string;
  pendingKey: PendingKey;
  /** The server was restored to before this device's key, until the next sign-in. */
  serverRestored: true;
  /** Welcome's "Use on this device only". */
  mode: "local";
  /** Edits stored until they have run (see waitingEdits.ts). */
  waitingEdits: WaitingEdit[];
};

export type SettingName = keyof SettingsMap;

export interface Settings {
  /** The value, or null when it is missing or not of its type. */
  get<K extends SettingName>(name: K): Promise<SettingsMap[K] | null>;
  put<K extends SettingName>(name: K, value: SettingsMap[K]): Promise<void>;
  del(name: SettingName): Promise<void>;
  /** Removes every setting. */
  clearAll(): Promise<void>;
}

/** The raw key-value store under {@link Settings}. */
export interface Kv {
  get(name: string): Promise<unknown>;
  put(name: string, value: unknown): Promise<void>;
  delete(name: string): Promise<void>;
  clear(): Promise<void>;
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isString = (v: unknown): v is string => typeof v === "string";

const valid: { [K in SettingName]: (v: unknown) => v is SettingsMap[K] } = {
  server: isString,
  session: isString,
  encryptionKey: isString,
  lastClientId: isString,
  lastUid: isString,
  lastEmail: isString,
  serverRestored: (v): v is true => v === true,
  mode: (v): v is "local" => v === "local",
  account: (v): v is AccountRecord =>
    isObject(v) && isString(v.email) && isString(v.clientId) && v.keyFormat === 2,
  pendingKey: (v): v is PendingKey => isObject(v) && isString(v.client_id) && isString(v.old_client_id) && isString(v.key),
  waitingEdits: (v): v is WaitingEdit[] => Array.isArray(v) && v.every((e) => isObject(e) && (isObject(e.command) || isString(e.command))),
};

export function createSettings(kv: Kv): Settings {
  return {
    async get(name) {
      const v = await kv.get(name);
      return valid[name](v) ? v : null;
    },
    put: (name, value) => kv.put(name, value),
    del: (name) => kv.delete(name),
    clearAll: () => kv.clear(),
  };
}

/** An in-memory {@link Kv} (tests). */
export function memoryKv(initial: Partial<SettingsMap> = {}): Kv & { data: Map<string, unknown> } {
  const data = new Map<string, unknown>(Object.entries(initial));
  return {
    data,
    get: (name) => Promise.resolve(data.get(name)),
    put: (name, value) => {
      data.set(name, value);
      return Promise.resolve();
    },
    delete: (name) => {
      data.delete(name);
      return Promise.resolve();
    },
    clear: () => {
      data.clear();
      return Promise.resolve();
    },
  };
}

const SETTINGS_DB = "velvet-settings";
const SETTINGS_STORE = "kv";

function openSettings(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(SETTINGS_DB, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(SETTINGS_STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("cannot open settings"));
  });
}

async function tx<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await openSettings();
  try {
    return await new Promise<T>((resolve, reject) => {
      const t = db.transaction(SETTINGS_STORE, mode);
      const r = f(t.objectStore(SETTINGS_STORE));
      t.oncomplete = () => resolve(r.result);
      t.onerror = () => reject(t.error ?? new Error("settings write failed"));
      t.onabort = () => reject(t.error ?? new Error("settings write aborted"));
    });
  } finally {
    db.close();
  }
}

/** The IndexedDB store. */
export const idbKv: Kv = {
  get: (name) => tx("readonly", (s) => s.get(name) as IDBRequest<unknown>),
  put: (name, value) => tx("readwrite", (s) => s.put(value, name)).then(() => undefined),
  delete: (name) => tx("readwrite", (s) => s.delete(name)).then(() => undefined),
  clear: () => tx("readwrite", (s) => s.clear()).then(() => undefined),
};

/** This worker's settings. */
export const settings: Settings = createSettings(idbKv);
export const get: Settings["get"] = (name) => settings.get(name);
export const put: Settings["put"] = (name, value) => settings.put(name, value);
export const del: Settings["del"] = (name) => settings.del(name);
export const clearAll: Settings["clearAll"] = () => settings.clearAll();
