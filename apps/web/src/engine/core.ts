// The engine host shared by the SharedWorker and dedicated-worker entry points.
/// <reference types="vite/client" />
import init, { PrioWasm } from "../../pkg/prio_wasm.js";
import type { KeyInfo } from "../core/generated/KeyInfo";
import { ownSyncUrl } from "../lib/joinLink";
import {
  type DeviceMode,
  type Event,
  type FromWorker,
  type JoinCheck,
  type JoinMode,
  type Request,
  type ServerProbe,
  type SyncState,
  type ToWorker,
  syncStatusFor,
  toErrorBody,
} from "./rpc";
import { uploadToNewServer } from "./upload";
import { currentTz, msUntilMidnight, setTzOverride, todayIn, tzTracker } from "./time";

const DB_NAME = "prio";
const SETTINGS_DB = "prio-settings";
const SETTINGS_STORE = "kv";
const KEY_NAME = "syncKey";
const SERVER_NAME = "server";
const MODE_NAME = "mode";
const LAST_CLIENT_NAME = "lastClientId";
const EDIT_SYNC_DELAY_MS = 2000;
const VISIBLE_SYNC_INTERVAL_MS = 60_000;
const PORT_TIMEOUT_MS = 90_000;
const SWEEP_INTERVAL_MS = 30_000;

// Playwright's page.clock does not reach workers, so tests shift the worker's clock through
// the `testNow` request. Only an e2e build (VITE_E2E=1, set by the e2e webServer) honours it;
// otherwise the offset is always 0.
let nowOffset = 0;
const now = () => Date.now() + nowOffset;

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

async function getString(name: string): Promise<string | null> {
  const v = await kv("readonly", (s) => s.get(name) as IDBRequest<unknown>);
  return typeof v === "string" ? v : null;
}

const putString = (name: string, value: string) => kv("readwrite", (s) => s.put(value, name));

/** The URL `key` was created on, normalized: only ever the fill-in for a missing server setting. */
const keyUrl = (key: string): string => PrioWasm.normalizeServer((JSON.parse(PrioWasm.legacyCheckKey(key)) as KeyInfo).url);

/** The server setting for a stored `key`. A device from before the setting existed has none: it is filled from the key's URL, offline. */
async function getServer(key: string): Promise<string> {
  const stored = await getString(SERVER_NAME);
  if (stored !== null) return stored;
  const url = keyUrl(key);
  await putString(SERVER_NAME, url);
  return url;
}

/** The device mode: a stored key means synced; otherwise `mode = "local"` means local; otherwise nothing is chosen yet. */
async function getMode(): Promise<DeviceMode> {
  if ((await getKey()) !== null) return "synced";
  return (await getString(MODE_NAME)) === "local" ? "local" : "welcome";
}

export interface PortLike {
  postMessage(m: FromWorker): void;
}

/** Starts the engine (once per worker) and returns the connection handler. */
export function createEngineHost(): { attach(port: PortLike): (msg: ToWorker) => void; ready: Promise<void> } {

  type PortState = { visible: boolean; lastSeen: number };
  const ports = new Map<PortLike, PortState>();

  function post(port: PortLike, m: FromWorker) {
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
  let zone: ReturnType<typeof tzTracker> | undefined;
  // Bumped by setKey/clearKey so an in-flight sync cannot overwrite the newer state.
  let keyEpoch = 0;
  // True while a join runs: the scheduler stays off the engine until it is done.
  let joining = false;
  // Test-only (e2e builds): makes the next join fail once.
  let failNextJoin = false;

  function setSyncState(next: SyncState) {
    syncState = next;
    broadcast({ type: "sync", state: syncState });
  }

  async function syncOnce() {
    const epoch = keyEpoch;
    const key = await getKey();
    const server = key === null ? null : await getServer(key);
    if (epoch !== keyEpoch) return;
    // No key (local only, or nothing chosen yet): never touch the network.
    if (key === null || server === null) {
      setSyncState({ status: "local", lastSyncedMs: syncState.lastSyncedMs });
      return;
    }
    if (joining) return; // the join syncs by itself
    setSyncState({ status: "syncing", lastSyncedMs: syncState.lastSyncedMs });
    try {
      await prio.legacySync(server, key);
      if (epoch !== keyEpoch) return;
      setSyncState({ status: "idle", lastSyncedMs: Date.now() });
    } catch (e) {
      if (epoch !== keyEpoch) return;
      const body = toErrorBody(e);
      const status = syncStatusFor(body.kind);
      if (status === "idle") console.error("prio worker: sync failed", body);
      const pendingUpload = status === "upload_pending" ? ((await prio.pendingUpload().catch(() => undefined)) ?? null) : undefined;
      if (epoch !== keyEpoch) return;
      setSyncState({ status, lastSyncedMs: syncState.lastSyncedMs, ...(pendingUpload !== undefined && { pendingUpload }) });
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

  /**
   * Joins `key` on `server`. Retrying passes the same mode and the same lastClientId. The key, the server and the
   * account's client id are stored only after success, for every mode: a failure leaves the device in its previous
   * mode and setting (and, for a KeepRemote whose wipe already committed, an empty replica, so a retry is a plain sync
   * that converges). With `upload`, it is instead `uploadToServer`, which the core refuses unless `server` has no data;
   * its server is stored before the upload (see `uploadToNewServer`), so a failed upload is retried there.
   */
  async function join(key: string, server: string, mode: JoinMode | null, upload = false) {
    PrioWasm.legacyCheckKey(key);
    server = PrioWasm.normalizeServer(server);
    const clientId = PrioWasm.legacyKeyClientId(key);
    if (joining) throw new Error("A join is in progress");
    // Before any await, so a sync cannot start in the gap; the bumped epoch also voids one already running.
    joining = true;
    keyEpoch++;
    const before = syncState;
    try {
      const last = await getString(LAST_CLIENT_NAME);
      if (inflight) await inflight.catch(() => undefined);
      setSyncState({ status: "syncing", lastSyncedMs: before.lastSyncedMs });
      if (failNextJoin) {
        failNextJoin = false;
        throw new Error("injected join failure");
      }
      if (upload) {
        const target = server;
        await uploadToNewServer(
          {
            getServer: () => getString(SERVER_NAME),
            setServer: (s) => (s === null ? kv("readwrite", (st) => st.delete(SERVER_NAME)).then(() => undefined) : putString(SERVER_NAME, s).then(() => undefined)),
            upload: () => prio.legacyUploadToServer(target, key),
            pendingUpload: async () => (await prio.pendingUpload()) ?? null,
          },
          target,
        );
      } else await prio.legacyJoin(server, key, last, mode);
      await putString(SERVER_NAME, server);
      await putString(KEY_NAME, key);
      await putString(LAST_CLIENT_NAME, clientId);
    } catch (e) {
      setSyncState(before);
      throw e;
    } finally {
      joining = false;
    }
    setSyncState({ status: "idle", lastSyncedMs: Date.now() });
    backgroundSync();
  }

  // ---- day rollover ----

  let lastToday = todayIn(currentTz(), now());

  // Follows a time-zone change (travel) while idle: the engine's republish broadcasts a change,
  // and the midnight timer moves to the new zone.
  async function syncZone() {
    if (zone && (await zone.sync())) armMidnight();
  }

  async function checkDay() {
    await syncZone();
    const t = todayIn(currentTz(), now());
    if (t !== lastToday) {
      lastToday = t;
      broadcast({ type: "change", revision: prio.revision() });
    }
  }

  let midnightTimer: ReturnType<typeof setTimeout> | undefined;
  function armMidnight() {
    clearTimeout(midnightTimer);
    midnightTimer = setTimeout(() => {
      void checkDay();
      armMidnight();
    }, msUntilMidnight(currentTz(), now()) + 250);
  }

  // ---- requests ----

  async function handle(req: Request): Promise<unknown> {
    // The machine's zone can change while the worker lives: tell the engine before answering.
    await syncZone();
    const today = () => todayIn(currentTz(), now());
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
        return JSON.parse(prio.task(req.taskId));
      case "reminders":
        return JSON.parse(prio.reminders(req.fromMs, req.toMs, req.allDayMinutes ?? undefined));
      case "planReminders":
        return JSON.parse(PrioWasm.planReminders(JSON.stringify(req.list), req.nowMs, JSON.stringify(req.shown)));
      case "pruneShown":
        return JSON.parse(PrioWasm.pruneShown(JSON.stringify(req.shown), req.nowMs));
      case "sync":
        return requestSync();
      // Tests and fixtures only: stores a key without joining. The UI goes through "join".
      case "setKey": {
        if (joining) throw new Error("A join is in progress");
        const key = req.key.trim(); // pasted keys often carry a newline or spaces
        PrioWasm.legacyCheckKey(key); // throws on a malformed key
        const clientId = PrioWasm.legacyKeyClientId(key);
        // The key's URL only fills a missing setting.
        const server = req.server !== undefined ? PrioWasm.normalizeServer(req.server) : ((await getString(SERVER_NAME)) ?? keyUrl(key));
        await putString(SERVER_NAME, server);
        await kv("readwrite", (s) => s.put(key, KEY_NAME));
        keyEpoch++; // after the write: a sync that starts in between would read the old key under the new epoch
        // Only a first record: a join (or an earlier sync) already stored the account this replica belongs to.
        if ((await getString(LAST_CLIENT_NAME)) === null) await putString(LAST_CLIENT_NAME, clientId);
        backgroundSync();
        return null;
      }
      case "clearKey": {
        if (joining) throw new Error("A join is in progress");
        await kv("readwrite", (s) => s.delete(KEY_NAME));
        await kv("readwrite", (s) => s.delete(SERVER_NAME)); // stored next to the key: a new join sets it again
        await putString(MODE_NAME, "local"); // lastClientId stays: turning sync on again with the same key is a plain sync
        keyEpoch++;
        setSyncState({ status: "local", lastSyncedMs: null });
        return null;
      }
      case "deviceMode":
        return getMode();
      case "setLocalOnly": {
        if (joining) throw new Error("A join is in progress");
        if ((await getKey()) !== null) throw new Error("A sync key is stored: remove it before choosing local only");
        await putString(MODE_NAME, "local");
        keyEpoch++;
        setSyncState({ status: "local", lastSyncedMs: null });
        return null;
      }
      case "checkJoin": {
        const key = req.key.trim();
        PrioWasm.legacyCheckKey(key);
        const server = PrioWasm.normalizeServer(req.server);
        return JSON.parse(await prio.legacyCheckJoin(server, key, await getString(LAST_CLIENT_NAME))) as JoinCheck;
      }
      case "join":
        await join(req.key.trim(), req.server, req.mode);
        return null;
      case "serverInfo": {
        const key = await getKey();
        return { server: key === null ? null : await getServer(key) };
      }
      case "probeServer": {
        const key = await getKey();
        // Without a key there is no account to ask about: a random one answers whether this is a sync server at all.
        const clientId = key === null ? crypto.randomUUID() : PrioWasm.legacyKeyClientId(key);
        return (await PrioWasm.legacyProbeServer(req.server, clientId)) as ServerProbe;
      }
      case "setServer": {
        if (joining) throw new Error("A join is in progress");
        const server = PrioWasm.normalizeServer(req.server);
        await putString(SERVER_NAME, server);
        keyEpoch++; // after the write, as in setKey
        backgroundSync();
        return null;
      }
      case "uploadToServer": {
        const key = await getKey();
        if (key === null) throw new Error("No sync key is stored");
        await join(key, req.server, null, true);
        return null;
      }
      case "resolveMismatch": {
        const key = await getKey();
        if (key === null) throw new Error("No sync key is stored");
        // lastClientId is this key's account, so the core runs the mode against the server's history.
        await join(key, await getServer(key), req.mode);
        return null;
      }
      case "checkRepeat":
        PrioWasm.checkRepeat(JSON.stringify(req.rule), JSON.stringify(req.when), req.deadline ?? undefined);
        return null;
      case "keyInfo": {
        const key = await getKey();
        return key === null ? null : (JSON.parse(PrioWasm.legacyCheckKey(key)) as KeyInfo);
      }
      case "showKey":
        return getKey();
      case "generateKey":
        return PrioWasm.legacyGenerateKey(ownSyncUrl(self.location.origin));
      case "testFailNextJoin":
        if (import.meta.env.VITE_E2E !== "1") throw new Error("testFailNextJoin is only available in e2e builds");
        failNextJoin = true;
        return null;
      case "testNow":
        if (import.meta.env.VITE_E2E !== "1") throw new Error("testNow is only available in e2e builds");
        if (req.ms !== null && !Number.isFinite(req.ms)) throw new Error("testNow needs a finite ms or null");
        nowOffset = req.ms === null ? 0 : req.ms - Date.now();
        await checkDay();
        return null;
      case "testTz":
        if (import.meta.env.VITE_E2E !== "1") throw new Error("testTz is only available in e2e builds");
        // Stands in for the machine's zone changing (travel); the day check then follows it the way it does in real use.
        setTzOverride(req.tz);
        await checkDay();
        return null;
      case "poke":
        if (req.reason === "focus") backgroundSync();
        else scheduleEditSync();
        return null;
    }
  }

  // Resolves once the engine is set up; rejects if setup fails.
  const ready: Promise<void> = (async () => {
    await init();
    const startTz = currentTz();
    prio = await PrioWasm.open(DB_NAME, startTz);
    zone = tzTracker(
      currentTz,
      startTz,
      (z) => prio.setTz(z),
      (e, z) => console.error(`prio worker: cannot switch to time zone ${z}; keeping the previous one`, e),
    );
    prio.onChange((revision: number) => {
      try {
        broadcast({ type: "change", revision });
      } catch (e) {
        console.error("prio worker: change callback", e);
      }
    });
    // Installs from before the last-account memory have a key and no lastClientId: take it from the key.
    // Installs from before the server setting have a key and no server: take it from the key's URL.
    try {
      const key = await getKey();
      if (key !== null && (await getString(LAST_CLIENT_NAME)) === null) await putString(LAST_CLIENT_NAME, PrioWasm.legacyKeyClientId(key));
      if (key !== null) await getServer(key);
    } catch (e) {
      console.error("prio worker: cannot record the last account or server", e);
    }
    armMidnight();
    setInterval(() => {
      void checkDay();
      if ([...ports.values()].some((p) => p.visible)) backgroundSync();
    }, VISIBLE_SYNC_INTERVAL_MS);
    setInterval(() => {
      const cutoff = Date.now() - PORT_TIMEOUT_MS;
      for (const [port, st] of ports) if (st.lastSeen < cutoff) ports.delete(port);
    }, SWEEP_INTERVAL_MS);
    backgroundSync();
  })();
  ready.catch((e: unknown) => console.error("prio worker: failed to start", e));


  /** Registers a page connection; returns the function that handles that page's messages. */
  function attach(port: PortLike): (msg: ToWorker) => void {
    ports.set(port, { visible: true, lastSeen: Date.now() });
    post(port, { type: "sync", state: syncState });
    return (msg) => {
      // A page we dropped as silent is alive after all: take it back. Its visibility is unknown until its next
      // heartbeat (which carries it), so assume hidden: a wrong "hidden" costs one interval, a wrong "visible" syncs for a hidden tab.
      let st = ports.get(port);
      if (!st && !("type" in msg && msg.type === "close")) {
        st = { visible: "type" in msg && (msg.type === "visibility" || msg.type === "heartbeat") ? msg.visible : false, lastSeen: Date.now() };
        ports.set(port, st);
      }
      if (st) st.lastSeen = Date.now();
      if ("type" in msg) {
        if (msg.type === "close") ports.delete(port);
        else if ((msg.type === "visibility" || msg.type === "heartbeat") && st) st.visible = msg.visible;
        return;
      }
      ready
        .then(() => handle(msg))
        .then(
          (result) => post(port, { id: msg.id, ok: true, result }),
          (e: unknown) => post(port, { id: msg.id, ok: false, error: toErrorBody(e) }),
        );
    };
  }

  return { attach, ready };
}
