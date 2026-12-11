// The engine host shared by the SharedWorker and dedicated-worker entry points.
/// <reference types="vite/client" />
import init, { PrioWasm } from "../../pkg/prio_wasm.js";
import type { Grant } from "../core/generated/Grant";
import type { KeyInfo } from "../core/generated/KeyInfo";
import { webDeviceName } from "../lib/deviceName";
import { ownSyncUrl } from "../lib/joinLink";
import {
  type AccountState,
  type AbortOutcome,
  type DeviceMode,
  type Event,
  type FromWorker,
  type JoinCheck,
  type JoinMode,
  type Me,
  type Request,
  type RotateOutcome,
  type ServerInfo,
  type ServerProbe,
  type SignInStep,
  type SyncState,
  type ToWorker,
  syncStatusFor,
  toErrorBody,
} from "./rpc";
import {
  type Attempt,
  type SessionConfig,
  type Signed,
  adoptPending,
  configOf,
  finishAdopted,
  isMoved,
  pendingOutcome,
  settleAborted,
  signedSession,
  syncAttempt,
} from "./session";
import { type PendingKey, clearAll, del, get, put, settings } from "./settings";
import { type PairCode, type Signed as NewSession, createSignIn } from "./signin";
import { uploadToNewServer } from "./upload";
import { currentTz, msUntilMidnight, setTzOverride, todayIn, tzTracker } from "./time";

const DB_NAME = "prio";
const EDIT_SYNC_DELAY_MS = 2000;
const VISIBLE_SYNC_INTERVAL_MS = 60_000;
const PORT_TIMEOUT_MS = 90_000;
const SWEEP_INTERVAL_MS = 30_000;

// Playwright's page.clock does not reach workers, so tests shift the worker's clock through
// the `testNow` request. Only an e2e build (VITE_E2E=1, set by the e2e webServer) honours it;
// otherwise the offset is always 0.
let nowOffset = 0;
const now = () => Date.now() + nowOffset;

// ---- settings (see settings.ts), owned by this worker only ----

/** The legacy sync key (until Task 10). */
const getKey = () => get("syncKey");

/** The URL `key` was created on, normalized: only ever the fill-in for a missing server setting. */
const keyUrl = (key: string): string => PrioWasm.normalizeServer((JSON.parse(PrioWasm.legacyCheckKey(key)) as KeyInfo).url);

/** The server setting for a stored `key`. A device from before the setting existed has none: it is filled from the key's URL, offline. */
async function getServer(key: string): Promise<string> {
  const stored = await get("server");
  if (stored !== null) return stored;
  const url = keyUrl(key);
  await put("server", url);
  return url;
}

/** The device mode: an account (or a legacy key) means synced; otherwise `mode = "local"` means local; otherwise nothing is chosen yet. */
async function getMode(): Promise<DeviceMode> {
  if ((await get("account")) !== null || (await getKey()) !== null) return "synced";
  return (await get("mode")) === "local" ? "local" : "welcome";
}

const J = JSON.stringify;

/** An error the page reads as the core's (`kind`, `message`). */
const coreError = (kind: string, message: string) => new Error(J({ kind, message }));

const SIGNED_OUT = "Signed out. Sign in again to keep syncing.";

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

  // ---- the core, as the session modules take it ----

  const pendingUpload = async () => (await prio.pendingUpload()) ?? null;
  const me = async (server: string, token: string) => JSON.parse(await PrioWasm.me(server, token)) as Me;
  const rejoin = async (cfg: SessionConfig) => JSON.parse(await prio.rejoin(J(cfg))) as { applied: number };
  const joinSession = (cfg: SessionConfig, last: string | null, mode: JoinMode | null) => prio.joinSession(J(cfg), last, mode);
  const newSession = async (json: Promise<string>) => JSON.parse(await json) as NewSession;

  const signIn = createSignIn({
    settings,
    deviceName: webDeviceName(self.navigator.userAgent),
    normalizeServer: (s) => PrioWasm.normalizeServer(s),
    info: async (server) => JSON.parse(await PrioWasm.accountInfo(server)) as ServerInfo,
    signup: (server, email, password, name, invite) => newSession(PrioWasm.signup(server, email, password, name, invite)),
    login: (server, email, password, name) => newSession(PrioWasm.login(server, email, password, name)),
    redeem: (server, grant, name) => newSession(PrioWasm.redeem(server, grant, name)),
    logout: (server, token) => PrioWasm.logout(server, token),
    me,
    parseKey: (text) => JSON.parse(PrioWasm.parseKey(text)) as { key: string; legacy_client_id: string | null },
    parsePairCode: (text) => JSON.parse(PrioWasm.parsePairCode(text)) as PairCode,
    legacyKeyServer: (key) => {
      try {
        return keyUrl(key);
      } catch {
        return null;
      }
    },
    newKey: () => PrioWasm.newKey(),
    keyWords: (raw) => PrioWasm.keyWords(raw),
    probeSession: async (cfg) => (await PrioWasm.probeSession(J(cfg))) as ServerProbe,
    checkSessionKey: async (cfg) => (await PrioWasm.checkSessionKey(J(cfg))) as "unlocks" | "no_data",
    checkJoinSession: async (cfg, last) => JSON.parse(await prio.checkJoinSession(J(cfg), last)) as JoinCheck,
    joinSession,
    rejoin,
    uploadSession: (cfg) => prio.uploadSession(J(cfg)),
    pendingUpload,
  });

  /** The legacy `prio1:` sync of a device without an account (Task 10 removes it). */
  async function legacyAttempt(key: string, started: () => void): Promise<Attempt> {
    const server = await getServer(key);
    started();
    try {
      await prio.legacySync(server, key);
      return { status: "idle", synced: true };
    } catch (e) {
      const body = toErrorBody(e);
      const status = syncStatusFor(body.kind);
      if (status === "upload_pending") return { status, pendingUpload: (await prio.pendingUpload().catch(() => undefined)) ?? null };
      return status === "idle" ? { status, error: body } : { status };
    }
  }

  async function syncOnce() {
    const epoch = keyEpoch;
    if (joining) return; // the join syncs by itself
    const started = () => {
      if (epoch === keyEpoch) setSyncState({ status: "syncing", lastSyncedMs: syncState.lastSyncedMs });
    };
    const attempt = await syncAttempt({
      settings,
      syncSession: (cfg) => prio.syncSession(J(cfg)),
      joinSession,
      rejoin,
      me,
      pendingUpload,
      isMoved,
      legacySync: (key) => legacyAttempt(key, started),
      started,
    });
    if (epoch !== keyEpoch) return;
    if (attempt.error) console.error("prio worker: sync failed", attempt.error);
    setSyncState({
      status: attempt.status,
      lastSyncedMs: attempt.synced ? Date.now() : syncState.lastSyncedMs,
      ...(attempt.applied !== undefined && { applied: attempt.applied }),
      ...(attempt.pendingUpload !== undefined && { pendingUpload: attempt.pendingUpload }),
      ...(attempt.keySettled !== undefined && { keySettled: attempt.keySettled }),
    });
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

  function syncNow() {
    requestSync().catch((e: unknown) => console.error("prio worker: sync error", e));
  }

  /** A sync nobody asked for (timer, edit, focus): none while the server moved or the account is disabled. */
  function backgroundSync() {
    if (syncState.status === "moved" || syncState.status === "disabled") return;
    syncNow();
  }

  /** Runs `f` with the scheduler off the engine (a sign-in, a join, a key replacement); an in-flight sync is voided. */
  async function exclusive<T>(f: () => Promise<T>): Promise<T> {
    if (joining) throw new Error("A join is in progress");
    joining = true;
    keyEpoch++;
    try {
      if (inflight) await inflight.catch(() => undefined);
      return await f();
    } finally {
      joining = false;
    }
  }

  /**
   * After an upload or a join the person chose: records the account, and finishes an adopted key's switch (its pending
   * key is this account's now), so the scheduler doesn't adopt and rejoin it again.
   */
  async function joined(x: Signed) {
    const p = await get("pendingKey");
    if (p !== null && p.client_id === x.account.clientId) await finishAdopted(settings, x);
    else await put("lastClientId", x.account.clientId);
  }

  /** This device's session, or the signed-out error. */
  async function signed(): Promise<Signed> {
    const x = await signedSession(settings);
    if (x === null) throw coreError("signed_out", SIGNED_OUT);
    return x;
  }

  /** Runs an account request with this device's session; a `signed_out` answer deletes the session. */
  async function withSession<T>(f: (x: Signed) => Promise<T>): Promise<T> {
    const x = await signed();
    try {
      return await f(x);
    } catch (e) {
      if (toErrorBody(e).kind === "signed_out") {
        await del("session");
        keyEpoch++;
        setSyncState({ status: "signed_out", lastSyncedMs: syncState.lastSyncedMs });
      }
      throw e;
    }
  }

  /** A sign-in op; a sign-in that ends stored makes this device synced. */
  async function signInOp(f: () => Promise<SignInStep>): Promise<SignInStep> {
    const step = await exclusive(f);
    if (step.step === "done") {
      setSyncState({ status: "idle", lastSyncedMs: Date.now() });
      syncNow();
    } else if (step.step === "unconfirmed") syncNow();
    return step;
  }

  /** The new key, after `rotateKey`'s commit (or a pending key's settle) went through: adopts it and rejoins. */
  async function adopt(x: Signed, p: PendingKey, account: Me): Promise<number> {
    const adopted = await adoptPending(settings, x, p, account);
    try {
      const { applied } = await rejoin(configOf(adopted));
      await finishAdopted(settings, adopted);
      setSyncState({ status: "idle", lastSyncedMs: Date.now() });
      return applied;
    } catch (e) {
      // The key is this device's now; the pending key stays, so the scheduler's next sync rejoins again.
      console.error("prio worker: the key was replaced, but this device couldn't switch to it yet", toErrorBody(e).kind);
      syncNow();
      return 0;
    }
  }

  async function rotateKey(password: string): Promise<RotateOutcome> {
    return exclusive(() =>
      withSession(async (x) => {
        await PrioWasm.checkPassword(x.server, x.token, password);
        // A replacement this device didn't learn the outcome of: settle it first (abort it if it is still open).
        const earlier = await get("pendingKey");
        if (earlier !== null) {
          let now = await me(x.server, x.token);
          let outcome = pendingOutcome(earlier.client_id, earlier.old_client_id, false, now.client_id);
          if (outcome === "keep") {
            await PrioWasm.rotateAbort(x.server, x.token, password);
            now = await me(x.server, x.token);
            outcome = pendingOutcome(earlier.client_id, earlier.old_client_id, true, now.client_id);
          }
          if (outcome === "adopt") {
            const applied = await adopt(x, earlier, now);
            return { outcome: "done", words: PrioWasm.keyWords(earlier.key), applied, earlier: true };
          }
          await del("pendingKey");
        }
        const account = await me(x.server, x.token);
        if (account.client_id !== x.account.clientId) {
          throw coreError("invalid_input", "This account's encryption key was replaced on another device: enter the new one.");
        }
        const cfg = { ...configOf(x), key_format: account.key_format === 1 ? 1 : 2 } as const;
        // Any failure here leaves the old key in use.
        const prepared = JSON.parse(await prio.rotatePrepare(J(cfg), password)) as { pending: PendingKey; dropped_earlier: boolean };
        const p = prepared.pending;
        try {
          await put("pendingKey", p); // from before the commit until its outcome is known
        } catch (e) {
          await PrioWasm.rotateAbort(x.server, x.token, password).catch(() => undefined);
          throw e;
        }
        type Commit = { outcome: "done"; key_format: number } | { outcome: "dropped"; error: unknown } | { outcome: "unknown"; error: unknown };
        const commit = JSON.parse(await PrioWasm.rotateCommit(x.server, x.token, password, J(p))) as Commit;
        if (commit.outcome === "dropped") {
          await del("pendingKey");
          throw new Error(J(commit.error));
        }
        if (commit.outcome === "unknown") {
          setSyncState({ status: "rotation_unfinished", lastSyncedMs: syncState.lastSyncedMs });
          return { outcome: "unknown" };
        }
        const applied = await adopt(x, p, { ...account, client_id: p.client_id, key_format: commit.key_format });
        return { outcome: "done", words: PrioWasm.keyWords(p.key), applied, earlier: false };
      }),
    );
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
      const last = await get("lastClientId");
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
            getServer: () => get("server"),
            setServer: (s) => (s === null ? del("server") : put("server", s)),
            upload: () => prio.legacyUploadToServer(target, key),
            pendingUpload: async () => (await prio.pendingUpload()) ?? null,
          },
          target,
        );
      } else await prio.legacyJoin(server, key, last, mode);
      await put("server", server);
      await put("syncKey", key);
      await put("lastClientId", clientId);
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
        const server = req.server !== undefined ? PrioWasm.normalizeServer(req.server) : ((await get("server")) ?? keyUrl(key));
        await put("server", server);
        await put("syncKey", key);
        keyEpoch++; // after the write: a sync that starts in between would read the old key under the new epoch
        // Only a first record: a join (or an earlier sync) already stored the account this replica belongs to.
        if ((await get("lastClientId")) === null) await put("lastClientId", clientId);
        backgroundSync();
        return null;
      }
      case "clearKey": {
        if (joining) throw new Error("A join is in progress");
        await del("syncKey");
        await del("server"); // stored next to the key: a new join sets it again
        await put("mode", "local"); // lastClientId stays: turning sync on again with the same key is a plain sync
        keyEpoch++;
        setSyncState({ status: "local", lastSyncedMs: null });
        return null;
      }
      case "deviceMode":
        return getMode();
      case "setLocalOnly": {
        if (joining) throw new Error("A join is in progress");
        if ((await getKey()) !== null || (await get("account")) !== null) throw new Error("A sync key is stored: remove it before choosing local only");
        await put("mode", "local");
        keyEpoch++;
        setSyncState({ status: "local", lastSyncedMs: null });
        return null;
      }
      case "checkJoin": {
        const key = req.key.trim();
        PrioWasm.legacyCheckKey(key);
        const server = PrioWasm.normalizeServer(req.server);
        return JSON.parse(await prio.legacyCheckJoin(server, key, await get("lastClientId"))) as JoinCheck;
      }
      case "join":
        await join(req.key.trim(), req.server, req.mode);
        return null;
      case "serverInfo": {
        if (req.server !== undefined) return JSON.parse(await PrioWasm.accountInfo(PrioWasm.normalizeServer(req.server))) as ServerInfo;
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
        await put("server", server);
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
      case "showKey": {
        if (req.password === undefined) return getKey();
        const password = req.password;
        return withSession(async (x) => {
          await PrioWasm.checkPassword(x.server, x.token, password);
          return { words: PrioWasm.keyWords(x.key), raw: x.key };
        });
      }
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
      case "account": {
        const [account, server, session, last] = await Promise.all([get("account"), get("server"), get("session"), get("lastClientId")]);
        if (account === null || server === null) return null;
        const state: AccountState = { server, email: account.email, clientId: account.clientId, keyFormat: account.keyFormat, signedIn: session !== null, syncedBefore: last !== null };
        return state;
      }
      case "signup":
        return signInOp(() => signIn.signup(req.server, req.email, req.password, req.invite));
      case "login":
        return signInOp(() => signIn.login(req.server, req.email, req.password));
      case "redeemCode":
        return signInOp(() => signIn.redeemCode(req.code));
      case "signInKey":
        return signInOp(() => signIn.key(req.key));
      case "signInContinue":
        return signInOp(() => signIn.continue(req.choice));
      case "signInCancel":
        await signIn.cancel();
        return null;
      case "signOut": {
        const removeData = req.removeData;
        await exclusive(async () => {
          await signIn.cancel();
          const [server, token] = await Promise.all([get("server"), get("session")]);
          if (server !== null && token !== null) {
            // Best effort: the session goes from this device whatever the server says.
            await PrioWasm.logout(server, token).catch((e: unknown) => console.error("prio worker: couldn't revoke the session", toErrorBody(e).kind));
          }
          await del("session");
          if (removeData) {
            await prio.clear();
            await clearAll(); // back to the welcome screen
          }
        });
        setSyncState({ status: removeData ? "local" : "signed_out", lastSyncedMs: removeData ? null : syncState.lastSyncedMs });
        syncNow();
        return null;
      }
      case "strength": {
        const local = req.email.split("@")[0] ?? "";
        return JSON.parse(PrioWasm.strength(req.password, J([req.email, local].filter((s) => s !== "")))) as unknown;
      }
      case "me":
        return withSession((x) => me(x.server, x.token));
      case "sessions":
        return withSession(async (x) => JSON.parse(await PrioWasm.sessions(x.server, x.token)) as unknown);
      case "revokeSession": {
        const id = req.sessionId;
        await withSession((x) => PrioWasm.revokeSession(x.server, x.token, id));
        return null;
      }
      case "createToken": {
        const { name, scopes, expiry } = req;
        return withSession(async (x) => {
          const t = JSON.parse(await PrioWasm.createToken(x.server, x.token, name, J(scopes), J(expiry))) as { token: string; id: number };
          // What an agent needs besides the key (as `prio token create` prints).
          return { token: t.token, id: t.id, server: x.server, clientId: x.account.clientId, keyFormat: x.account.keyFormat };
        });
      }
      case "changePassword": {
        const { current, next, revoke } = req;
        await withSession((x) => PrioWasm.changePassword(x.server, x.token, current, next, J(revoke)));
        return null;
      }
      case "setTaskwarrior": {
        const on = req.on;
        return withSession((x) => PrioWasm.setTaskwarrior(x.server, x.token, on));
      }
      case "verifyResend":
        await withSession((x) => PrioWasm.verifyResend(x.server, x.token));
        return null;
      // The emailed links open on this site: its own server.
      case "verifyEmail":
        await PrioWasm.verifyEmail(ownSyncUrl(self.location.origin), req.token);
        if (syncState.status === "email_unconfirmed") syncNow();
        return null;
      case "resetRequest":
        await PrioWasm.resetRequest(PrioWasm.normalizeServer(req.server), req.email);
        return null;
      case "resetConfirm":
        await PrioWasm.resetConfirm(ownSyncUrl(self.location.origin), req.token, req.password);
        return null;
      case "pairCode":
        return withSession(async (x) => {
          const g = JSON.parse(await PrioWasm.pair(x.server, x.token)) as Grant;
          return { code: PrioWasm.pairLink(x.server, g.grant, x.key), expiresMs: g.expires_ms };
        });
      case "rotateKey":
        return rotateKey(req.password);
      case "rotateAbort": {
        const password = req.password;
        // (The server answers 204 when nothing is pending, so an abort after another device's is no error.)
        const settled = await exclusive(() =>
          withSession(async (x) => {
            await PrioWasm.rotateAbort(x.server, x.token, password);
            return settleAborted(settings, x, me, adopt);
          }),
        );
        const keySettled = settled.outcome === "adopted" ? "adopted" : settled.dropped ? "dropped" : undefined;
        setSyncState({
          status: "idle",
          lastSyncedMs: syncState.lastSyncedMs,
          ...(keySettled !== undefined && { keySettled }),
          ...(settled.outcome === "adopted" && settled.applied > 0 && { applied: settled.applied }),
        });
        syncNow();
        const result: AbortOutcome = settled.outcome === "adopted" ? { outcome: "adopted", applied: settled.applied } : { outcome: "cancelled" };
        return result;
      }
      case "deleteAccount": {
        const password = req.password;
        await exclusive(() =>
          withSession(async (x) => {
            await PrioWasm.deleteAccount(x.server, x.token, password);
            // Local data stays on the device: it is local only now.
            for (const name of ["session", "account", "server", "encryptionKey", "pendingKey"] as const) await del(name);
            await put("mode", "local");
          }),
        );
        setSyncState({ status: "local", lastSyncedMs: null });
        return null;
      }
      case "uploadSession":
        await exclusive(() =>
          withSession(async (x) => {
            await prio.uploadSession(J(configOf(x)));
            await joined(x);
          }),
        );
        setSyncState({ status: "idle", lastSyncedMs: Date.now() });
        return null;
      case "resolveSession": {
        const mode = req.mode;
        const applied = await exclusive(() =>
          withSession(async (x) => {
            const cfg = configOf(x);
            const n = mode === "Rejoin" ? (await rejoin(cfg)).applied : (await joinSession(cfg, await get("lastClientId"), mode), 0);
            await joined(x);
            return n;
          }),
        );
        setSyncState({ status: "idle", lastSyncedMs: Date.now(), ...(applied > 0 && { applied }) });
        return null;
      }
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
      if (key !== null && (await get("lastClientId")) === null) await put("lastClientId", PrioWasm.legacyKeyClientId(key));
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
