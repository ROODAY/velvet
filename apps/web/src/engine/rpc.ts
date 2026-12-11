import type { Command } from "../core/generated/Command";
import type { ErrorBody } from "../core/generated/ErrorBody";
import type { Reminder } from "../core/generated/Reminder";
import type { ListKey } from "../core/generated/ListKey";
import type { RepeatRule } from "../core/generated/RepeatRule";
import type { When } from "../core/generated/When";
import type { ErrorKind } from "../core/generated/ErrorKind";
import type { JoinCheck } from "../core/generated/JoinCheck";
import type { JoinMode } from "../core/generated/JoinMode";
import type { ServerProbe } from "../core/generated/ServerProbe";
import type { Me } from "../core/generated/Me";
import type { ServerInfo } from "../core/generated/ServerInfo";
import type { SessionInfo } from "../core/generated/SessionInfo";
import type { Strength } from "../core/generated/Strength";

/** `welcome`: nothing chosen yet. `local`: this device only, no sync. `synced`: has an account (or a legacy sync key). */
export type DeviceMode = "welcome" | "local" | "synced";

export type SyncState = {
  /**
   * `unknown_account`: the server lacks this account. `history_mismatch`: its tasks don't follow this device's (offer
   * KeepRemote or Merge). `upload_pending`: an upload to another server hasn't finished (offer to retry it, or KeepRemote).
   * `signed_out`: the account is kept but has no session (sign in again). `email_unconfirmed`: the account's address
   * isn't confirmed yet. `rotation_in_progress`: the account's key is being replaced (sync waits). `rotation_unfinished`:
   * this device's key replacement didn't settle (cancel it). `disabled`: the server's operator disabled the account.
   * `moved`: the server redirects elsewhere (reload to follow it). `moved` and `disabled` stop background syncs.
   */
  status:
    | "idle"
    | "syncing"
    | "offline"
    | "rejected"
    | "unknown_account"
    | "history_mismatch"
    | "upload_pending"
    | "local"
    | "signed_out"
    | "email_unconfirmed"
    | "rotation_in_progress"
    | "rotation_unfinished"
    | "disabled"
    | "moved";
  lastSyncedMs: number | null;
  /** With `upload_pending`: the server the unfinished upload is for. */
  pendingUpload?: string | null;
  /** Set once, on the state after a sync that rejoined the account's new history: this device's changes it added. */
  applied?: number;
  /**
   * Set once, on the state after this device's pending key (a key replacement whose outcome it didn't learn) settled:
   * `adopted` (the replacement had gone through: this device uses the new key now) or `dropped` (it never will).
   */
  keySettled?: "adopted" | "dropped";
};

/**
 * The account this device signs in to; never the token or the key. `syncedBefore`: this device's tasks have synced
 * with an account before (so "Add this device's changes" can apply to a mismatch).
 */
export type AccountState = { server: string; email: string; clientId: string; keyFormat: 1 | 2; signedIn: boolean; syncedBefore: boolean } | null;

/** Where a sign-in stands: every sign-in op resolves with the next step. */
export type SignInStep =
  /** A legacy `prio://join` link was read: sign in with a password on `server` (its key is kept). */
  | { step: "password"; server: string | null }
  /** The account has tasks: enter its 24 words or its key. `rotated`: its key was replaced on another device. */
  | { step: "key"; rotated: boolean }
  /** A new key: show its words; `signInContinue {choice: "words_saved"}` goes on. */
  | { step: "words"; words: string }
  /** Both sides have tasks: choose a `JoinMode` ("Rejoin" only when `rejoin`). */
  | { step: "question"; recommendRejoin: boolean; rejoin: boolean }
  /** The server has no tasks for the account: `signInContinue {choice: "upload"}`. */
  | { step: "upload" }
  /** An upload to `server` hasn't finished: only `KeepRemote` continues. */
  | { step: "upload_pending"; server: string }
  /** Signed up; the address needs confirming before anything syncs. Everything is stored. */
  | { step: "unconfirmed" }
  /** Signed in; `applied`: this device's changes added onto a replaced key's history. */
  | { step: "done"; applied: number };

/**
 * An agent token's expiry: never, 30 or 90 days, a time (ms), or a date (`YYYY-MM-DD`) that is the last day it works
 * in `tz` (IANA; the core resolves it, as the CLI's `--expires <date>`).
 */
export type TokenExpiry = "never" | { days: 30 | 90 } | { at_ms: number } | { date: string; tz: string };

/**
 * What `rotateKey` did. `done`: the account is under the key `words` spells; `applied`: this device's changes added
 * onto its history; `earlier`: it is the key of an earlier replacement from this device that had gone through (no new
 * one was started). `unknown`: the server didn't answer the commit; the new key is kept and settled later.
 */
export type RotateOutcome = { outcome: "done"; words: string; applied: number; earlier: boolean } | { outcome: "unknown" };

/** What `rotateAbort` did; `applied` as `RotateOutcome`'s. */
export type AbortOutcome = { outcome: "cancelled" } | { outcome: "adopted"; applied: number };

export type { JoinCheck, JoinMode, Me, ServerInfo, ServerProbe, SessionInfo, Strength };

export type Request = { id: number } & (
  | { op: "exec"; command: Command }
  | { op: "lists" }
  | { op: "listView"; key: ListKey }
  | { op: "allTasks"; keys: ListKey[] }
  | { op: "starred" }
  | { op: "task"; taskId: string }
  | { op: "reminders"; fromMs: number; toMs: number; allDayMinutes: number | null }
  /** The core's reminder policy: what to show now and what to arm timers for. `shown` maps key to fire time (ms). */
  | { op: "planReminders"; list: Reminder[]; nowMs: number; shown: Record<string, number> }
  | { op: "pruneShown"; shown: Record<string, number>; nowMs: number }
  | { op: "sync" }
  /** `server` defaults to the key's URL (the fill-in). */
  | { op: "setKey"; key: string; server?: string }
  /** Turns sync off on this device: forgets the key, keeps the tasks and `lastClientId`, and sets the mode to local. */
  | { op: "clearKey" }
  | { op: "deviceMode" }
  /** Welcome's "Use on this device only". */
  | { op: "setLocalOnly" }
  /** Whether joining `key` needs a question (resolves to a `JoinCheck`). */
  | { op: "checkJoin"; key: string; server: string }
  /** Joins `key` on `server`; both are stored only after success, for every mode. `mode` is null when no question was asked. */
  | { op: "join"; key: string; server: string; mode: JoinMode | null }
  /** This device's server setting (resolves to `{server}`; null without a key). Legacy: Task 10 removes this form. */
  | { op: "serverInfo"; server?: undefined }
  /** What the server at `server` offers (resolves to a `ServerInfo`). */
  | { op: "serverInfo"; server: string }
  /** The account (resolves to an `AccountState`). */
  | { op: "account" }
  | { op: "signup"; server: string; email: string; password: string; invite: string | null }
  | { op: "login"; server: string; email: string; password: string }
  /** A pairing code (or a legacy `prio://join` link). */
  | { op: "redeemCode"; code: string }
  /** At the `key` step: 24 words, the raw key or a `prio1:` key. */
  | { op: "signInKey"; key: string }
  | { op: "signInContinue"; choice: "words_saved" | "upload" | JoinMode }
  /** Drops a sign-in in progress: its session is revoked, nothing is stored. */
  | { op: "signInCancel" }
  /** Signs out (the session is revoked when the server answers); `removeData` also empties this device. */
  | { op: "signOut"; removeData: boolean }
  | { op: "strength"; password: string; email: string }
  | { op: "me" }
  | { op: "sessions" }
  /** `sessionId`: a `SessionInfo` id (`id` is the request's own). */
  | { op: "revokeSession"; sessionId: number }
  /** Resolves to `{token, id, server, clientId, keyFormat}`: the token is shown once. */
  | { op: "createToken"; name: string; scopes: string[]; expiry: TokenExpiry }
  /** `revoke`: the ids of sessions to sign out. */
  | { op: "changePassword"; current: string; next: string; revoke: number[] }
  /** Resolves to the new setting. */
  | { op: "setTaskwarrior"; on: boolean }
  | { op: "verifyResend" }
  | { op: "verifyEmail"; token: string }
  | { op: "resetRequest"; server: string; email: string }
  | { op: "resetConfirm"; token: string; password: string }
  /** A pairing code for another device (resolves to `{code, expiresMs}`). */
  | { op: "pairCode" }
  /** Replaces the account's encryption key (resolves to a `RotateOutcome`). */
  | { op: "rotateKey"; password: string }
  /**
   * Drops a pending key replacement (this device's or another's). Resolves to an `AbortOutcome`: `adopted` when this
   * device's own replacement had in fact gone through (its key is adopted, as a sync would).
   */
  | { op: "rotateAbort"; password: string }
  /** Deletes the account; this device keeps its tasks, local only. */
  | { op: "deleteAccount"; password: string }
  /** After `unknown_account`: uploads this device's tasks to the account's server. */
  | { op: "uploadSession" }
  /** After `history_mismatch`: joins the account's server keeping its tasks, merging, or rejoining. */
  | { op: "resolveSession"; mode: "KeepRemote" | "Merge" | "Rejoin" }
  /** What `server` says about this device's account, without syncing or saving (resolves to a `ServerProbe`). */
  | { op: "probeServer"; server: string }
  /** Saves the server setting and syncs there. */
  | { op: "setServer"; server: string }
  /** Uploads this device's tasks to `server`, which must have no data for the account, then saves the setting. */
  | { op: "uploadToServer"; server: string }
  /** After a `history_mismatch`: rejoin the stored key on the stored server, keeping the server's tasks or merging. */
  | { op: "resolveMismatch"; mode: "KeepRemote" | "Merge" }
  /** Checks a repeat the way saving the task would (valid rule, a date, no deadline) without saving; rejects with the core's error. */
  | { op: "checkRepeat"; rule: RepeatRule; when: When | null; deadline: string | null }
  | { op: "keyInfo" }
  /** The stored sync key itself (the secret), for the Settings "Show key" panel; null when there is none. Legacy: Task 10 removes this form. */
  | { op: "showKey"; password?: undefined }
  /** The account's encryption key after the password (resolves to `{words, raw}`). */
  | { op: "showKey"; password: string }
  | { op: "generateKey" }
  | { op: "poke"; reason: "focus" | "edit" }
  /** Test-only (e2e builds): the next `join` fails once with an injected error. */
  | { op: "testFailNextJoin" }
  /** Test-only (reached through the `?test=1` hook): shifts the worker's notion of now; null restores the real clock. */
  | { op: "testNow"; ms: number | null }
  /** Test-only (e2e builds): makes the worker see this IANA zone as the machine's (a trip); null restores the real one. */
  | { op: "testTz"; tz: string | null }
);

/** A request as the caller writes it: the client assigns the id. */
export type RequestBody = Request extends infer R ? (R extends unknown ? Omit<R, "id"> : never) : never;

export type Event = { type: "change"; revision: number } | { type: "sync"; state: SyncState };

/**
 * Page-to-worker messages that are not requests: tab visibility (for the 60 s sync timer),
 * a heartbeat that repeats the visibility (the worker drops ports silent for 90 s), and close (page is going away).
 */
export type PageMessage = { type: "visibility"; visible: boolean } | { type: "heartbeat"; visible: boolean } | { type: "close" };

export type ToWorker = Request | PageMessage;

/** Dedicated-worker fallback handshake: the first message the page gets. */
export type Handshake = { type: "ready" } | { type: "locked" } | { type: "error"; message: string };

export type Response = { id: number } & ({ ok: true; result: unknown } | { ok: false; error: ErrorBody });

export type FromWorker = Response | Event | Handshake;

export function isResponse(m: FromWorker): m is Response {
  return "id" in m;
}

/** Another tab already runs the engine (only in the dedicated-worker fallback). */
export class EngineBusyError extends Error {
  constructor() {
    super("Prio is open in another tab");
    this.name = "EngineBusyError";
  }
}

/** The error a failed call rejects with. */
export class EngineError extends Error {
  readonly kind: ErrorBody["kind"];
  /** The server's error code, on `account` errors. */
  readonly code: string | undefined;
  constructor(body: ErrorBody) {
    super(body.message);
    this.name = "EngineError";
    this.kind = body.kind;
    this.code = body.code;
  }
}

// A Record, so adding an ErrorKind in Rust (and regenerating) fails to compile until it is listed here.
const KNOWN_KINDS: Record<ErrorKind, true> = { invalid_input: true, not_found: true, duplicate_list_name: true, sync_unreachable: true, sync_rejected: true, unknown_account: true, history_mismatch: true, upload_pending: true, signed_out: true, wrong_key: true, rotation_in_progress: true, email_unconfirmed: true, account: true, storage: true, corrupt: true };

/** Parses the JSON body wasm errors carry; anything else (including an unknown `kind`) becomes a `storage` error. */
export function toErrorBody(e: unknown): ErrorBody {
  const message = e instanceof Error ? e.message : String(e);
  try {
    const parsed = JSON.parse(message) as Partial<ErrorBody>;
    if (typeof parsed.kind === "string" && Object.hasOwn(KNOWN_KINDS, parsed.kind) && typeof parsed.message === "string") {
      return { kind: parsed.kind, message: parsed.message, ...(typeof parsed.code === "string" && { code: parsed.code }) };
    }
  } catch {
    // not JSON
  }
  return { kind: "storage", message };
}

/** The sync status a failed sync shows; `idle` for failures that aren't about the server (they are logged). */
export function syncStatusFor(kind: ErrorKind): SyncState["status"] {
  switch (kind) {
    case "sync_rejected":
      return "rejected";
    case "unknown_account":
    case "history_mismatch":
    case "upload_pending":
    case "signed_out":
    case "rotation_in_progress":
    case "email_unconfirmed":
      return kind;
    case "sync_unreachable":
      return "offline";
    default:
      return "idle";
  }
}
