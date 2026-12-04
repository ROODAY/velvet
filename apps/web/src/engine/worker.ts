// The one engine for the origin. Runs as a SharedWorker; every tab talks to it over a port.
import init, { PrioWasm } from "../../pkg/prio_wasm.js";
import type { KeyInfo } from "../core/generated/KeyInfo";
import {
  type Event,
  type FromWorker,
  type Request,
  type SyncState,
  type ToWorker,
  toErrorBody,
} from "./rpc";
import { msUntilMidnight, todayIn } from "./time";

declare const self: SharedWorkerGlobalScope;

const DB_NAME = "prio";
const SETTINGS_DB = "prio-settings";
const SETTINGS_STORE = "kv";
const KEY_NAME = "syncKey";
const EDIT_SYNC_DELAY_MS = 2000;
const VISIBLE_SYNC_INTERVAL_MS = 60_000;

const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;

// ---- settings (the sync key), owned by this worker only ----

function openSettings(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(SETTINGS_DB, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(SETTINGS_STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("cannot open settings"));
  });
}

async function kv<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await openSettings();
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(SETTINGS_STORE, mode);
      const r = f(tx.objectStore(SETTINGS_STORE));
      tx.oncomplete = () => resolve(r.result);
      tx.onerror = () => reject(tx.error ?? new Error("settings write failed"));
      tx.onabort = () => reject(tx.error ?? new Error("settings write aborted"));
    });
  } finally {
    db.close();
  }
}

async function getKey(): Promise<string | null> {
  const v = await kv("readonly", (s) => s.get(KEY_NAME) as IDBRequest<unknown>);
  return typeof v === "string" ? v : null;
}

// ---- connections ----

const ports = new Map<MessagePort, { visible: boolean }>();

function post(port: MessagePort, m: FromWorker) {
  try {
    port.postMessage(m);
  } catch (e) {
    console.error("prio worker: post failed", e);
  }
}

function broadcast(e: Event) {
  for (const port of ports.keys()) post(port, e);
}

// ---- sync scheduler ----

let syncState: SyncState = { status: "idle", lastSyncedMs: null };
let inflight: Promise<SyncState> | null = null;
let rerun = false;
let editTimer: ReturnType<typeof setTimeout> | undefined;
let prio: PrioWasm;

function setSyncState(next: SyncState) {
  syncState = next;
  broadcast({ type: "sync", state: syncState });
}

async function syncOnce() {
  const key = await getKey();
  if (key === null) {
    setSyncState({ status: "nokey", lastSyncedMs: syncState.lastSyncedMs });
    return;
  }
  setSyncState({ status: "syncing", lastSyncedMs: syncState.lastSyncedMs });
  try {
    await prio.sync(key);
    setSyncState({ status: "idle", lastSyncedMs: Date.now() });
  } catch (e) {
    const body = toErrorBody(e);
    const status = body.kind === "sync_rejected" ? "rejected" : body.kind === "sync_unreachable" ? "offline" : "idle";
    if (status === "idle") console.error("prio worker: sync failed", body);
    setSyncState({ status, lastSyncedMs: syncState.lastSyncedMs });
  }
}

/** Runs a sync; a request that arrives while one runs makes it run once more. */
function requestSync(): Promise<SyncState> {
  if (inflight) {
    rerun = true;
    return inflight;
  }
  inflight = (async () => {
    try {
      do {
        rerun = false;
        await syncOnce();
      } while (rerun);
    } finally {
      inflight = null;
    }
    return syncState;
  })();
  return inflight;
}

function backgroundSync() {
  requestSync().catch((e: unknown) => console.error("prio worker: sync error", e));
}

function scheduleEditSync() {
  clearTimeout(editTimer);
  editTimer = setTimeout(backgroundSync, EDIT_SYNC_DELAY_MS);
}

// ---- day rollover ----

let lastToday = todayIn(tz);

function checkDay() {
  const t = todayIn(tz);
  if (t !== lastToday) {
    lastToday = t;
    broadcast({ type: "change", revision: prio.revision() });
  }
}

function armMidnight() {
  setTimeout(() => {
    checkDay();
    armMidnight();
  }, msUntilMidnight(tz) + 250);
}

// ---- requests ----

async function handle(req: Request): Promise<unknown> {
  const today = () => todayIn(tz);
  switch (req.op) {
    case "exec": {
      const before = prio.revision();
      const out: unknown = JSON.parse(await prio.exec(JSON.stringify(req.command)));
      if (prio.revision() !== before) scheduleEditSync();
      return out;
    }
    case "lists":
      return JSON.parse(prio.lists(today()));
    case "listView":
      return JSON.parse(prio.listView(JSON.stringify(req.key), today()));
    case "allTasks":
      return JSON.parse(prio.allTasks(JSON.stringify(req.keys), today()));
    case "starred":
      return JSON.parse(prio.starred(today()));
    case "task":
      return JSON.parse(prio.task(req.id));
    case "reminders":
      return JSON.parse(prio.reminders(req.fromMs, req.toMs, req.allDayMinutes ?? undefined));
    case "sync":
      return requestSync();
    case "setKey": {
      PrioWasm.checkKey(req.key); // throws on a malformed key
      await kv("readwrite", (s) => s.put(req.key, KEY_NAME));
      backgroundSync();
      return null;
    }
    case "clearKey": {
      await kv("readwrite", (s) => s.delete(KEY_NAME));
      setSyncState({ status: "nokey", lastSyncedMs: null });
      return null;
    }
    case "keyInfo": {
      const key = await getKey();
      return key === null ? null : (JSON.parse(PrioWasm.checkKey(key)) as KeyInfo);
    }
    case "generateKey":
      return PrioWasm.generateKey(`${self.location.origin}/sync`);
    case "poke":
      if (req.reason === "focus") backgroundSync();
      else scheduleEditSync();
      return null;
  }
}

const ready: Promise<void> = (async () => {
  await init();
  prio = await PrioWasm.open(DB_NAME, tz);
  prio.onChange((revision: number) => {
    try {
      broadcast({ type: "change", revision });
    } catch (e) {
      console.error("prio worker: change callback", e);
    }
  });
  armMidnight();
  setInterval(() => {
    checkDay();
    if ([...ports.values()].some((p) => p.visible)) backgroundSync();
  }, VISIBLE_SYNC_INTERVAL_MS);
  backgroundSync();
})();
ready.catch((e: unknown) => console.error("prio worker: failed to start", e));

self.onconnect = (ev: MessageEvent) => {
  const port = ev.ports[0];
  ports.set(port, { visible: true });
  post(port, { type: "sync", state: syncState });
  port.onmessage = (m: MessageEvent<ToWorker>) => {
    const msg = m.data;
    if ("type" in msg) {
      const entry = ports.get(port);
      if (entry) entry.visible = msg.visible;
      return;
    }
    ready
      .then(() => handle(msg))
      .then(
        (result) => post(port, { id: msg.id, ok: true, result }),
        (e: unknown) => post(port, { id: msg.id, ok: false, error: toErrorBody(e) }),
      );
  };
  port.start();
};
