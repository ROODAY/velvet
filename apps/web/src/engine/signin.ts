// The sign-in state machine: the CLI's `pick_key` and `signed_in` (crates/velvet-cli/src/account_cmd.rs), for the
// worker. Pure: the core and the settings come in as deps, so Vitest runs it. The session it gets is held here, in
// memory, until every step succeeds; nothing is stored before, and on cancel or failure the session is revoked.

import type { JoinCheck } from "../core/generated/JoinCheck";
import type { JoinMode } from "../core/generated/JoinMode";
import type { Me } from "../core/generated/Me";
import type { ServerInfo } from "../core/generated/ServerInfo";
import type { ServerProbe } from "../core/generated/ServerProbe";
import { type SignInStep, toErrorBody } from "./rpc";
import { type PutBack, type Replayed, type SessionConfig, pendingOutcome } from "./session";
import type { AccountRecord, Settings } from "./settings";

/** A new session, as the core's `signup`, `login` and `redeem` give it. */
export type Signed = { token: string; client_id: string; key_format: number; uid?: string | null };

/**
 * Whether to ask what happens to this device's tasks before signing in to another account (the CLI's
 * `asks_about_other_account`): only when the device has local data; both uids known: they differ; else the last
 * client id differs from the account's, unless `sameEmailAndServer` (the stored account's email, ignoring case, and
 * server are the ones being signed in to: a key replacement elsewhere changed the client id, not the account). A
 * never-synced device never asks.
 */
export function asksAboutOtherAccount(hasLocal: boolean, lastUid: string | null, lastClient: string | null, uid: string | null, clientId: string, sameEmailAndServer: boolean): boolean {
  if (!hasLocal) return false;
  if (lastUid !== null && uid !== null) return lastUid !== uid;
  return !sameEmailAndServer && lastClient !== null && lastClient !== clientId;
}

/** What `parsePairCode` reads: a pairing code. */
export type PairCode = { kind: "pair"; server: string; grant: string; key: string };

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
  /** The raw key of 24 words or a raw key. */
  parseKey(text: string): { key: string };
  parsePairCode(text: string): PairCode;
  newKey(): string;
  keyWords(raw: string): string;
  probeSession(cfg: SessionConfig): Promise<ServerProbe>;
  checkSessionKey(cfg: SessionConfig): Promise<"unlocks" | "no_data">;
  checkJoinSession(cfg: SessionConfig, last: string | null): Promise<JoinCheck>;
  /** This device had the account under this client id before (also under a key replaced since). `last`: of the account it last synced with. */
  knowsAccount(clientId: string, last: string | null): Promise<boolean>;
  /**
   * The server was restored to before this device's key (`cfg`: its client id from then, and this device's key): puts
   * the account back under that key. Resolves to its new client id. `current`: the client id this device had.
   */
  putBack(cfg: SessionConfig, password: string, current: string): Promise<{ client_id: string; key_format: number }>;
  joinSession(cfg: SessionConfig, last: string | null, mode: JoinMode | null): Promise<PutBack>;
  rejoin(cfg: SessionConfig): Promise<Replayed>;
  uploadSession(cfg: SessionConfig): Promise<unknown>;
  pendingUpload(): Promise<string | null>;
  /** This device holds a live task or list. */
  hasLocalData(): Promise<boolean>;
  /** Empties this device's tasks (what sign-out with removal does). */
  clear(): Promise<void>;
};

/** "N changes from this device were added after the key change." */
export function changesAdded(n: number): string {
  return n === 1 ? "1 change from this device was added after the key change." : `${n} changes from this device were added after the key change.`;
}

/** "N changes from this device weren't added": what a rejoin left out. */
export function changesLeftOut(n: number): string {
  return n === 1
    ? "1 change from this device wasn't added: the account has a newer version, or deleted it."
    : `${n} changes from this device weren't added: the account has newer versions, or deleted them.`;
}

/** "The server was missing N changes": what this device put back. */
export function changesPutBack(n: number): string {
  return n === 1 ? "The server was missing 1 change. This device put it back." : `The server was missing ${n} changes. This device put them back.`;
}

/** What a sync did with this device's changes, in words; null when there is nothing to say. */
export function changesReport({ applied = 0, leftOut = 0, putBack = 0 }: { applied?: number; leftOut?: number; putBack?: number }): string | null {
  const said = [...(applied > 0 ? [changesAdded(applied)] : []), ...(leftOut > 0 ? [changesLeftOut(leftOut)] : []), ...(putBack > 0 ? [changesPutBack(putBack)] : [])];
  return said.length > 0 ? said.join(" ") : null;
}

const CONFIRM_OR_PASSWORD = "Couldn't sign in. Check your password, or confirm your email first.";
const UNREACHABLE = "Couldn't reach that address.";
const NOT_VELVET = "That address isn't a Velvet server.";
const HAS_TASKS = "This account already has tasks: enter its 24 words or its key.";
const DISABLED = "This account is disabled. Ask the server's operator.";

const CANCELLED = "the sign-in was cancelled";

/** An error carrying a core error body as its message, so `toErrorBody` reads the kind (and code) back. */
const coreError = (kind: string, message: string, code?: string) => new Error(JSON.stringify({ kind, message, ...(code !== undefined && { code }) }));

/** Wraps an error that keeps the sign-in where it is (its session too): the person can try again. */
class Stay {
  constructor(readonly error: unknown) {}
}

type KeySource = "given" | "pending" | "stored" | "generated";

type Pending = {
  server: string;
  email: string;
  signed: Signed;
  signup: boolean;
  /** The account's id on the server, when it sent one. */
  uid: string | null;
  /** "Remove them from this device" was chosen: cleared once the key is verified. */
  removeLocal?: boolean;
  /** The pairing code's key, kept while the other-account question waits. */
  given?: string | null;
  /** This device's tasks were cleared by this sign-in. */
  cleared?: boolean;
  /** The server requires a confirmed address (`info.email_confirmation`); only asked on signup. */
  confirmation: boolean;
  /** The account as stored before this sign-in (`same_account` compares with it). */
  before: AccountRecord | null;
  /** What it signed in with, unless that was a pairing code. */
  password?: string;
  key?: string;
  source?: KeySource;
  found?: "unlocks" | "no_data";
  /** The step it waits at; null before the first. */
  step: SignInStep | null;
};

const keyFormat = (n: number): 2 => {
  if (n === 2) return n;
  throw coreError("corrupt", `corrupt data: unknown key format ${n}`);
};

export function createSignIn(deps: SignInDeps) {
  const s = deps.settings;
  // The sign-in in progress. The SharedWorker serves every tab, so there is one for all of them: a sign-in started in
  // any tab replaces it (and revokes its session).
  let pending: Pending | null = null;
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
    if (p === null) throw coreError("invalid_input", "no sign-in is in progress");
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
    if (body.kind === "account" && body.code?.startsWith("http_")) return coreError("account", NOT_VELVET, body.code);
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
  async function start(server: string, email: string | null, signup: boolean, get: () => Promise<Signed>, given: string | null, password?: string) {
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
    let uid = signed.uid ?? null;
    if (email === null) {
      try {
        const me = await deps.me(server, signed.token);
        email = me.email;
        uid = uid ?? me.uid ?? null;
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
    pending = { server, email, signed, signup, uid, confirmation, before, step: null, ...(password !== undefined && { password }) };
    return run(async (p) => {
      // Before the key step, and before anything is uploaded or cleared: this device's tasks belong to another account.
      const lastEmail = await s.get("lastEmail");
      const sameEmailAndServer = lastEmail !== null && lastEmail.trim().toLowerCase() === p.email.trim().toLowerCase() && (await s.get("server")) === p.server;
      const ask = asksAboutOtherAccount(await deps.hasLocalData(), await s.get("lastUid"), await lastClientId(), p.uid, signed.client_id, sameEmailAndServer);
      if (ask) {
        p.given = given;
        return { step: "other_account", other: (await s.get("lastEmail")) ?? null, email: p.email };
      }
      return pickKey(p, given);
    });
  }

  /** Rule 2: the key, first that applies. */
  async function pickKey(p: Pending, given: string | null): Promise<SignInStep> {
    const id = p.signed.client_id;
    if (given !== null) return withKey(p, given, "given");
    const pendingKey = await s.get("pendingKey");
    if (pendingKey !== null && pendingKey.client_id === id) return withKey(p, pendingKey.key, "pending");
    const stored = await s.get("encryptionKey");
    if (stored !== null && p.before?.clientId === id) return withKey(p, stored, "stored");
    if (p.signup) return generated(p);
    if (stored !== null && p.before !== null && (await sameAccount(p))) {
      const current = p.before.clientId;
      if (p.password !== undefined && current === (await lastClientId()) && (await deps.knowsAccount(id, current)) && (await deps.pendingUpload()) === null) {
        // The server was restored to before this device's key.
        const now = await deps.putBack(cfgOf(p, stored), p.password, current);
        p.signed = { ...p.signed, ...now };
        return withKey(p, stored, "stored");
      }
      // Another device did that: the key is the same.
      const found = await deps.checkSessionKey(cfgOf(p, stored)).catch(() => null);
      if (found === "unlocks") return withKey(p, stored, "stored");
    }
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
    // "Remove them from this device": the key is verified and nothing is pending, so clear right before joining.
    if (p.removeLocal && !p.cleared) {
      await deps.clear();
      p.cleared = true;
    }
    return mode(p);
  }

  /** The account this replica last synced with. */
  const lastClientId = async () => (await s.get("lastClientId")) ?? null;

  /** Whether this device synced this server before (its last account, and the server setting). */
  async function syncedHere(p: Pending, last: string | null): Promise<boolean> {
    return last !== null && (await s.get("server")) === p.server;
  }

  /** Whether this device likely holds the account's own tasks under an older key: not when they are another account's ("Add them"). */
  const recommendRejoin = async (p: Pending, last: string | null) => p.removeLocal === undefined && (await syncedHere(p, last));

  /** Rule 6: how this device's tasks meet the account's, when nothing was chosen. */
  async function mode(p: Pending): Promise<SignInStep> {
    const id = p.signed.client_id;
    const last = p.cleared ? null : await lastClientId();
    // This replica synced this account before: what the server lost since, it puts back.
    if (last === id || (!p.cleared && (await deps.knowsAccount(id, last)))) return join(p, null);
    const rotated = p.before !== null && p.before.clientId !== id && (await sameAccount(p));
    if (rotated) return join(p, "Rejoin");
    const here = await syncedHere(p, last);
    const replaced = here && last !== null && last !== id && p.found === "unlocks";
    // Rejoin adds the changes since this replica last synced: a replica that never synced has none to add.
    if (replaced || (await deps.checkJoinSession(cfgOf(p), last)).ask) return { step: "question", recommendRejoin: await recommendRejoin(p, last), rejoin: last !== null };
    return join(p, null);
  }

  /** Joins (rule 7 maps its refusals to steps), then stores (rule 8). */
  async function join(p: Pending, mode: JoinMode | "upload" | null): Promise<SignInStep> {
    const cfg = cfgOf(p);
    const last = p.cleared ? null : await lastClientId();
    let replayed: Replayed & { putBack?: number } = { applied: 0, leftOut: 0 };
    try {
      if (mode === "upload") await deps.uploadSession(cfg);
      else if (mode === "Rejoin") replayed = await deps.rejoin(cfg);
      else replayed = { applied: 0, ...(await deps.joinSession(cfg, last, mode)) };
    } catch (e) {
      const body = toErrorBody(e);
      if (body.code === "other_tasks") return { step: "question", recommendRejoin: false, rejoin: false };
      if (body.code === "no_tasks" || body.kind === "unknown_account") return { step: "upload" };
      if (body.kind === "history_mismatch") return { step: "question", recommendRejoin: true, rejoin: true };
      if (body.code === "choose_join") return { step: "question", recommendRejoin: await recommendRejoin(p, last), rejoin: last !== null };
      if (body.kind === "upload_pending") {
        const upload = await deps.pendingUpload();
        if (upload !== null && upload !== p.server) return { step: "upload_pending", server: upload };
      }
      throw e;
    }
    await store(p, true);
    const { applied, leftOut, putBack = 0 } = replayed;
    return { step: "done", applied, leftOut, ...(putBack > 0 && { putBack }) };
  }

  /** Rule 8: stores the sign-in, the session last; then deletes a stale 0.3.x key and settles a pending key. */
  async function store(p: Pending, joined: boolean) {
    // Cancelled while its join ran (cancel doesn't wait): its session is revoked, so nothing may be stored.
    if (pending !== p) throw coreError("invalid_input", CANCELLED);
    const id = p.signed.client_id;
    const thisAccount = await sameAccount(p); // before the server setting is written
    if (pending !== p) throw coreError("invalid_input", CANCELLED); // cancelled while that ran
    await s.put("encryptionKey", p.key!);
    await s.put("account", { email: p.email, clientId: id, keyFormat: keyFormat(p.signed.key_format) });
    if (joined) await s.put("lastClientId", id);
    await s.put("lastEmail", p.email);
    if (p.uid !== null) await s.put("lastUid", p.uid);
    else await s.del("lastUid");
    await s.put("server", p.server);
    await s.del("serverRestored");
    await s.put("session", p.signed.token);
    // Signed in from here on: what's left only warns.
    try {
      const pk = await s.get("pendingKey");
      if (pk !== null) {
        // A pending key is settled by the account's client id; one of another account is never dropped (it may be
        // the only copy of that account's new key).
        const outcome = pendingOutcome(pk.client_id, pk.old_client_id, false, id);
        if (outcome === "adopt" || (outcome === "drop" && thisAccount)) await s.del("pendingKey");
      }
    } catch (e) {
      console.error("velvet worker: signed in, but couldn't tidy the settings", toErrorBody(e).kind);
    }
  }

  /** `signInContinue`: what each step accepts. */
  async function next(p: Pending, choice: "words_saved" | "upload" | "add_local" | "remove_local" | JoinMode): Promise<SignInStep> {
    const refuse = () => new Stay(coreError("invalid_input", `${choice} doesn't answer this step`));
    const step = p.step;
    switch (step?.step) {
      case "other_account":
        if (choice !== "add_local" && choice !== "remove_local") throw refuse();
        p.removeLocal = choice === "remove_local";
        return pickKey(p, p.given ?? null);
      case "words":
        if (choice !== "words_saved") throw refuse();
        return wordsSaved(p);
      case "question":
        if (choice === "words_saved" || choice === "upload" || choice === "add_local" || choice === "remove_local" || (choice === "Rejoin" && !step.rejoin)) throw refuse();
        return join(p, choice);
      case "upload":
        if (choice === "words_saved" || choice === "add_local" || choice === "remove_local") throw refuse();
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
      return start(srv, email.trim(), false, () => deps.login(srv, email.trim(), password, deps.deviceName), null, password);
    },

    /** A pairing code. One the core refuses (a 0.3.x link among them) throws its error as it is. */
    async redeemCode(code: string): Promise<SignInStep> {
      const c = deps.parsePairCode(code);
      const srv = deps.normalizeServer(c.server);
      return start(srv, null, false, () => deps.redeem(srv, c.grant, deps.deviceName), c.key);
    },

    /** At the key step: the entered key. A key the core refuses (a 0.3.x key among them) stays on the step, with its error. */
    key(text: string): Promise<SignInStep> {
      return run(async (p) => {
        if (p.step?.step !== "key") throw new Stay(coreError("invalid_input", "no key is asked for"));
        let parsed: { key: string };
        try {
          parsed = deps.parseKey(text);
        } catch (e) {
          throw new Stay(e);
        }
        return withKey(p, parsed.key, "given");
      });
    },

    continue(choice: "words_saved" | "upload" | "add_local" | "remove_local" | JoinMode): Promise<SignInStep> {
      return run((p) => next(p, choice));
    },

    /** Drops the sign-in in progress (its session is revoked). */
    async cancel(): Promise<void> {
      cancels++;
      await drop();
    },
  };
}
