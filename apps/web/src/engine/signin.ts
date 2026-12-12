// The sign-in state machine: the CLI's `pick_key` and `signed_in` (crates/prio-cli/src/account_cmd.rs), for the
// worker. Pure: the core and the settings come in as deps, so Vitest runs it. The session it gets is held here, in
// memory, until every step succeeds; nothing is stored before, and on cancel or failure the session is revoked.

import type { JoinCheck } from "../core/generated/JoinCheck";
import type { JoinMode } from "../core/generated/JoinMode";
import type { Me } from "../core/generated/Me";
import type { ServerInfo } from "../core/generated/ServerInfo";
import type { ServerProbe } from "../core/generated/ServerProbe";
import { type SignInStep, toErrorBody } from "./rpc";
import { type SessionConfig, pendingOutcome } from "./session";
import type { AccountRecord, Settings } from "./settings";

/** A new session, as the core's `signup`, `login` and `redeem` give it. */
export type Signed = { token: string; client_id: string; key_format: number };

/** What `parsePairCode` reads: a pairing code, or a legacy `prio://join` link (no grant: it needs the password). */
export type PairCode =
  | { kind: "pair"; server: string; grant: string; key: string }
  | { kind: "join"; server: string | null; key: string; client_id: string };

export type SignInDeps = {
  settings: Settings;
  /** This device's name on the account's device list. */
  deviceName: string;
  normalizeServer(server: string): string;
  info(server: string): Promise<ServerInfo>;
  signup(server: string, email: string, password: string, deviceName: string, invite: string | null): Promise<Signed>;
  login(server: string, email: string, password: string, deviceName: string): Promise<Signed>;
  redeem(server: string, grant: string, deviceName: string): Promise<Signed>;
  logout(server: string, token: string): Promise<void>;
  me(server: string, token: string): Promise<Me>;
  /** The raw key of 24 words, a raw key or a `prio1:` key (with its client id). */
  parseKey(text: string): { key: string; legacy_client_id: string | null };
  parsePairCode(text: string): PairCode;
  /** The server a legacy `prio1:` key names, normalized; null if it can't be read. */
  legacyKeyServer(syncKey: string): string | null;
  newKey(): string;
  keyWords(raw: string): string;
  probeSession(cfg: SessionConfig): Promise<ServerProbe>;
  checkSessionKey(cfg: SessionConfig): Promise<"unlocks" | "no_data">;
  checkJoinSession(cfg: SessionConfig, last: string | null): Promise<JoinCheck>;
  joinSession(cfg: SessionConfig, last: string | null, mode: JoinMode | null): Promise<unknown>;
  rejoin(cfg: SessionConfig): Promise<{ applied: number }>;
  uploadSession(cfg: SessionConfig): Promise<unknown>;
  pendingUpload(): Promise<string | null>;
};

/** "N changes from this device were added after the key change." */
export function changesAdded(n: number): string {
  return n === 1 ? "1 change from this device was added after the key change." : `${n} changes from this device were added after the key change.`;
}

const CONFIRM_OR_PASSWORD = "Couldn't sign in. Check your password, or confirm your email first.";
const UNREACHABLE = "Couldn't reach that address.";
const NOT_PRIO = "That address isn't a Prio server.";
const OTHER_PRIO1 = "This prio1 key belongs to another account.";
const HAS_TASKS = "This account already has tasks: enter its 24 words or its key.";
const DISABLED = "This account is disabled. Ask the server's operator.";

const CANCELLED = "invalid input: the sign-in was cancelled";

/** An error carrying a core error body as its message, so `toErrorBody` reads the kind (and code) back. */
const coreError = (kind: string, message: string, code?: string) => new Error(JSON.stringify({ kind, message, ...(code !== undefined && { code }) }));

/** Wraps an error that keeps the sign-in where it is (its session too): the person can try again. */
class Stay {
  constructor(readonly error: unknown) {}
}

type KeySource = "given" | "pending" | "legacy" | "stored" | "generated";

type Pending = {
  server: string;
  email: string;
  signed: Signed;
  signup: boolean;
  /** The server requires a confirmed address (`info.email_confirmation`); only asked on signup. */
  confirmation: boolean;
  /** The account as stored before this sign-in (`same_account` compares with it). */
  before: AccountRecord | null;
  key?: string;
  source?: KeySource;
  found?: "unlocks" | "no_data";
  /** The step it waits at; null before the first. */
  step: SignInStep | null;
};

const keyFormat = (n: number): 1 | 2 => {
  if (n === 1 || n === 2) return n;
  throw coreError("corrupt", `corrupt data: unknown key format ${n}`);
};

export function createSignIn(deps: SignInDeps) {
  const s = deps.settings;
  // The sign-in in progress. The SharedWorker serves every tab, so there is one for all of them: a sign-in started in
  // any tab replaces it (and revokes its session).
  let pending: Pending | null = null;
  // A legacy `prio://join` link's key, kept for the next `login` (rule 1).
  let kept: { key: string; clientId: string } | null = null;
  // Bumped by every cancel: a sign-in whose session was still being made when a cancel came (from any tab; cancel
  // doesn't wait for it) sees the bump and ends.
  let cancels = 0;

  const cfgOf = (p: Pending, key = p.key!): SessionConfig => ({
    server: p.server,
    token: p.signed.token,
    client_id: p.signed.client_id,
    key,
    key_format: keyFormat(p.signed.key_format),
  });

  /** The account stored before has this email and server. */
  async function sameAccount(p: Pending): Promise<boolean> {
    return p.before !== null && p.before.email.toLowerCase() === p.email.toLowerCase() && (await s.get("server")) === p.server;
  }

  async function revoke(server: string, token: string) {
    try {
      await deps.logout(server, token);
    } catch {
      // Best effort: nothing refers to the session.
    }
  }

  /** Ends the sign-in in progress: its session is revoked. */
  async function drop() {
    const p = pending;
    pending = null;
    if (p !== null) await revoke(p.server, p.signed.token);
  }

  /**
   * Runs a step of the sign-in in progress. A `Stay` error keeps it where it was; any other error ends it (revoked,
   * nothing stored). A step that resolves `done` or `unconfirmed` ends it too.
   */
  async function run(f: (p: Pending) => Promise<SignInStep>): Promise<SignInStep> {
    const p = pending;
    if (p === null) throw coreError("invalid_input", "invalid input: no sign-in is in progress");
    try {
      const step = await f(p);
      if (step.step === "done" || step.step === "unconfirmed") pending = null;
      else p.step = step;
      return step;
    } catch (e) {
      if (e instanceof Stay) throw e.error;
      if (pending === p) await drop();
      throw e;
    }
  }

  /** Rule 1's messages for a failed `signup`, `login` or `redeem`. */
  async function sessionError(e: unknown, server: string): Promise<Error> {
    const body = toErrorBody(e);
    if (body.kind === "sync_unreachable") return coreError("sync_unreachable", UNREACHABLE);
    if (body.kind === "account" && body.code?.startsWith("http_")) return coreError("account", NOT_PRIO, body.code);
    if (body.kind === "account" && body.code === "wrong_credentials") {
      const confirm = await deps.info(server).then(
        (i) => i.email_confirmation,
        () => false,
      );
      return coreError("account", confirm ? CONFIRM_OR_PASSWORD : body.message, body.code);
    }
    return e instanceof Error ? e : coreError(body.kind, body.message);
  }

  /**
   * Starts a sign-in with the session `get` makes, then picks its key. `email` null: the account's, from `me` (a
   * pairing code).
   */
  async function start(server: string, email: string | null, signup: boolean, get: () => Promise<Signed>, given: { key: string; clientId: string | null } | null) {
    const gen = cancels; // before drop(): a cancel while it revokes the earlier sign-in counts
    await drop();
    let signed: Signed;
    let confirmation = false;
    try {
      if (signup) confirmation = (await deps.info(server)).email_confirmation;
      signed = await get();
    } catch (e) {
      throw await sessionError(e, server);
    }
    if (email === null) {
      try {
        email = (await deps.me(server, signed.token)).email;
      } catch (e) {
        await revoke(server, signed.token);
        throw e;
      }
    }
    const before = await s.get("account");
    if (cancels !== gen) {
      await revoke(server, signed.token);
      throw coreError("invalid_input", CANCELLED);
    }
    pending = { server, email, signed, signup, confirmation, before, step: null };
    kept = null;
    return run((p) => pickKey(p, given));
  }

  /** Rule 2: the key, first that applies. */
  async function pickKey(p: Pending, given: { key: string; clientId: string | null } | null): Promise<SignInStep> {
    const id = p.signed.client_id;
    if (given !== null) {
      if (given.clientId !== null && given.clientId !== id) throw coreError("invalid_input", OTHER_PRIO1);
      return withKey(p, given.key, "given");
    }
    const pendingKey = await s.get("pendingKey");
    if (pendingKey !== null && pendingKey.client_id === id) return withKey(p, pendingKey.key, "pending");
    const syncKey = await s.get("syncKey");
    if (syncKey !== null) {
      try {
        const parsed = deps.parseKey(syncKey);
        if (parsed.legacy_client_id === id) return withKey(p, parsed.key, "legacy");
      } catch {
        // A damaged legacy key is no key.
      }
    }
    const stored = await s.get("encryptionKey");
    if (stored !== null && p.before?.clientId === id) return withKey(p, stored, "stored");
    if (p.signup) return generated(p);
    // The probe reads only what the server holds: any key will do for its config.
    let probe: ServerProbe;
    try {
      probe = await deps.probeSession(cfgOf(p, deps.newKey()));
    } catch (e) {
      if (toErrorBody(e).kind === "sync_rejected") throw (await refusal(p)) ?? e;
      throw e;
    }
    if (probe === "no_data") return generated(p);
    if (probe === "refused") {
      // An unconfirmed or disabled account says so here; otherwise the key step asks and its check explains.
      const why = await refusal(p);
      if (why !== null) throw why;
    }
    return keyStep(p);
  }

  async function keyStep(p: Pending): Promise<SignInStep> {
    const rotated = p.before !== null && p.before.clientId !== p.signed.client_id && (await sameAccount(p));
    return { step: "key", rotated };
  }

  /** Rule 3: a new key shows its words first. */
  function generated(p: Pending): SignInStep {
    p.key = deps.newKey();
    p.source = "generated";
    return { step: "words", words: deps.keyWords(p.key) };
  }

  /** After the words: signup with confirmation stores everything now, else on to the check. */
  async function wordsSaved(p: Pending): Promise<SignInStep> {
    if (p.signup && p.confirmation) {
      // The server refuses every check until the address is confirmed. The scheduler's first sync after that is a
      // join, which uploads this device's tasks (lastClientId stays unset).
      await store(p, false);
      return { step: "unconfirmed" };
    }
    return check(p);
  }

  async function withKey(p: Pending, key: string, source: KeySource): Promise<SignInStep> {
    p.key = key;
    p.source = source;
    return check(p);
  }

  /** Why the session route refuses (the CLI's `rejected_why`): an unconfirmed or disabled account, else null. */
  async function refusal(p: Pending): Promise<Error | null> {
    try {
      await deps.me(p.server, p.signed.token);
    } catch (m) {
      const body = toErrorBody(m);
      if (body.kind === "email_unconfirmed") return m instanceof Error ? m : coreError(body.kind, body.message);
      if (body.kind === "account" && body.code === "account_disabled") return coreError("account", DISABLED, body.code);
    }
    return null;
  }

  /** The error for a refused check: {@link refusal}'s, else the refusal itself. */
  async function rejected(p: Pending, e: unknown): Promise<Error> {
    return (await refusal(p)) ?? (e instanceof Error ? e : coreError("sync_rejected", toErrorBody(e).message));
  }

  /** Rule 4: the key opens the account's data, or there is none. */
  async function check(p: Pending): Promise<SignInStep> {
    let found: "unlocks" | "no_data";
    try {
      found = await deps.checkSessionKey(cfgOf(p));
    } catch (e) {
      const body = toErrorBody(e);
      if (p.source === "generated" && body.kind === "wrong_key") throw coreError("invalid_input", HAS_TASKS);
      if (body.kind === "wrong_key") {
        // An entered key stays on the key step; a key this device had moves there.
        if (p.source === "given" && p.step?.step === "key") throw new Stay(e);
        return keyStep(p);
      }
      if (body.kind === "sync_rejected") throw await rejected(p, e);
      throw e;
    }
    if (p.source === "generated" && found === "unlocks") throw coreError("invalid_input", HAS_TASKS);
    p.found = found;
    // Rule 5: an unfinished upload to another server.
    const upload = await deps.pendingUpload();
    if (upload !== null && upload !== p.server) return { step: "upload_pending", server: upload };
    return mode(p);
  }

  /**
   * The account this replica last synced with: `lastClientId`, or, on an install from before that setting (pre-0.3.0,
   * which never ran 0.3.x's fill-in), its `prio1:` key's client id.
   */
  async function lastClientId(): Promise<string | null> {
    const last = await s.get("lastClientId");
    if (last !== null) return last;
    const syncKey = await s.get("syncKey");
    if (syncKey === null) return null;
    try {
      return deps.parseKey(syncKey).legacy_client_id;
    } catch {
      return null; // a damaged legacy key is no key
    }
  }

  /** Whether this device synced this server before (its last account, and the server setting or a legacy key's). */
  async function syncedHere(p: Pending, last: string | null): Promise<boolean> {
    if (last === null) return false;
    if ((await s.get("server")) === p.server) return true;
    const syncKey = await s.get("syncKey");
    return syncKey !== null && deps.legacyKeyServer(syncKey) === p.server;
  }

  /** Rule 6: how this device's tasks meet the account's, when nothing was chosen. */
  async function mode(p: Pending): Promise<SignInStep> {
    const id = p.signed.client_id;
    const last = await lastClientId();
    if (last === id) {
      // This replica synced this account before: a server without its data needs the upload, not a sync.
      if (p.found === "no_data") return { step: "upload" };
      return join(p, null);
    }
    const rotated = p.before !== null && p.before.clientId !== id && (await sameAccount(p));
    if (rotated) return join(p, "Rejoin");
    const here = await syncedHere(p, last);
    const replaced = here && last !== null && last !== id && p.found === "unlocks";
    // Rejoin adds the changes since this replica last synced: a replica that never synced has none to add.
    if (replaced || (await deps.checkJoinSession(cfgOf(p), last)).ask) return { step: "question", recommendRejoin: here, rejoin: last !== null };
    return join(p, null);
  }

  /** Joins (rule 7 maps its refusals to steps), then stores (rule 8). */
  async function join(p: Pending, mode: JoinMode | "upload" | null): Promise<SignInStep> {
    const cfg = cfgOf(p);
    const last = await lastClientId();
    let applied = 0;
    try {
      if (mode === "upload") await deps.uploadSession(cfg);
      else if (mode === "Rejoin") applied = (await deps.rejoin(cfg)).applied;
      else await deps.joinSession(cfg, last, mode);
    } catch (e) {
      const body = toErrorBody(e);
      if (body.code === "other_tasks") return { step: "question", recommendRejoin: false, rejoin: false };
      if (body.code === "no_tasks" || body.kind === "unknown_account") return { step: "upload" };
      if (body.kind === "history_mismatch") return { step: "question", recommendRejoin: true, rejoin: true };
      if (body.code === "choose_join") return { step: "question", recommendRejoin: await syncedHere(p, last), rejoin: last !== null };
      if (body.kind === "upload_pending") {
        const upload = await deps.pendingUpload();
        if (upload !== null && upload !== p.server) return { step: "upload_pending", server: upload };
      }
      throw e;
    }
    await store(p, true);
    return { step: "done", applied };
  }

  /** Rule 8: stores the sign-in, the session last; then drops a legacy key and settles a pending key. */
  async function store(p: Pending, joined: boolean) {
    // Cancelled while its join ran (cancel doesn't wait): its session is revoked, so nothing may be stored.
    if (pending !== p) throw coreError("invalid_input", CANCELLED);
    const id = p.signed.client_id;
    const thisAccount = await sameAccount(p); // before the server setting is written
    if (pending !== p) throw coreError("invalid_input", CANCELLED); // cancelled while that ran
    await s.put("encryptionKey", p.key!);
    await s.put("account", { email: p.email, clientId: id, keyFormat: keyFormat(p.signed.key_format) });
    if (joined) await s.put("lastClientId", id);
    await s.put("server", p.server);
    await s.put("session", p.signed.token);
    // Signed in from here on: what's left only warns.
    try {
      // A legacy key is done with once an account is stored: this device's tasks go to the account (by the join, or by
      // the scheduler's first sync after a confirmation), and a key left behind would keep the device synced after
      // the account is gone. Its own account's key is in encryptionKey now when it was the one used.
      if ((await s.get("syncKey")) !== null) await s.del("syncKey");
      const pk = await s.get("pendingKey");
      if (pk !== null) {
        // A pending key is settled by the account's client id; one of another account is never dropped (it may be
        // the only copy of that account's new key).
        const outcome = pendingOutcome(pk.client_id, pk.old_client_id, false, id);
        if (outcome === "adopt" || (outcome === "drop" && thisAccount)) await s.del("pendingKey");
      }
    } catch (e) {
      console.error("prio worker: signed in, but couldn't tidy the settings", toErrorBody(e).kind);
    }
  }

  /** `signInContinue`: what each step accepts. */
  async function next(p: Pending, choice: "words_saved" | "upload" | JoinMode): Promise<SignInStep> {
    const refuse = () => new Stay(coreError("invalid_input", `invalid input: ${choice} doesn't answer this step`));
    const step = p.step;
    switch (step?.step) {
      case "words":
        if (choice !== "words_saved") throw refuse();
        return wordsSaved(p);
      case "question":
        if (choice === "words_saved" || choice === "upload" || (choice === "Rejoin" && !step.rejoin)) throw refuse();
        return join(p, choice);
      case "upload":
        if (choice === "words_saved") throw refuse();
        return join(p, choice);
      case "upload_pending":
        if (choice !== "KeepRemote") throw refuse();
        return join(p, choice);
      default:
        throw refuse();
    }
  }

  return {
    signup(server: string, email: string, password: string, invite: string | null): Promise<SignInStep> {
      const srv = deps.normalizeServer(server);
      return start(srv, email.trim(), true, () => deps.signup(srv, email.trim(), password, deps.deviceName, invite), null);
    },

    login(server: string, email: string, password: string): Promise<SignInStep> {
      const srv = deps.normalizeServer(server);
      const given = kept === null ? null : { key: kept.key, clientId: kept.clientId };
      return start(srv, email.trim(), false, () => deps.login(srv, email.trim(), password, deps.deviceName), given);
    },

    async redeemCode(code: string): Promise<SignInStep> {
      const c = deps.parsePairCode(code);
      if (c.kind === "join") {
        // No grant: the link's key waits for a password sign-in.
        await drop();
        kept = { key: c.key, clientId: c.client_id };
        return { step: "password", server: c.server === null ? null : deps.normalizeServer(c.server) };
      }
      const srv = deps.normalizeServer(c.server);
      return start(srv, null, false, () => deps.redeem(srv, c.grant, deps.deviceName), { key: c.key, clientId: null });
    },

    /** At the key step: the entered key. A malformed key or another account's `prio1:` key stays on the step. */
    key(text: string): Promise<SignInStep> {
      return run(async (p) => {
        if (p.step?.step !== "key") throw new Stay(coreError("invalid_input", "invalid input: no key is asked for"));
        let parsed: { key: string; legacy_client_id: string | null };
        try {
          parsed = deps.parseKey(text);
        } catch (e) {
          throw new Stay(e);
        }
        if (parsed.legacy_client_id !== null && parsed.legacy_client_id !== p.signed.client_id) throw new Stay(coreError("invalid_input", OTHER_PRIO1));
        return withKey(p, parsed.key, "given");
      });
    },

    continue(choice: "words_saved" | "upload" | JoinMode): Promise<SignInStep> {
      return run((p) => next(p, choice));
    },

    /** Drops the sign-in in progress (its session is revoked) and a kept legacy link. */
    async cancel(): Promise<void> {
      cancels++;
      kept = null;
      await drop();
    },
  };
}
