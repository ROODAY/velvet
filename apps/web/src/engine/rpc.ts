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

/** `welcome`: nothing chosen yet. `local`: this device only, no sync. `synced`: has a sync key. */
export type DeviceMode = "welcome" | "local" | "synced";

export type SyncState = {
  /**
   * `unknown_account`: the server lacks this account. `history_mismatch`: its tasks don't follow this device's (offer
   * KeepRemote or Merge). `upload_pending`: an upload to another server hasn't finished (offer to retry it, or KeepRemote).
   */
  status: "idle" | "syncing" | "offline" | "rejected" | "unknown_account" | "history_mismatch" | "upload_pending" | "local";
  lastSyncedMs: number | null;
  /** With `upload_pending`: the server the unfinished upload is for. */
  pendingUpload?: string | null;
};

export type { JoinCheck, JoinMode, ServerProbe };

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
  /** This device's server setting (resolves to `{server}`; null without a key). */
  | { op: "serverInfo" }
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
  /** The stored sync key itself (the secret), for the Settings "Show key" panel; null when there is none. */
  | { op: "showKey" }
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
  constructor(body: ErrorBody) {
    super(body.message);
    this.name = "EngineError";
    this.kind = body.kind;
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
      return parsed as ErrorBody;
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
      return kind;
    case "sync_unreachable":
      return "offline";
    default:
      return "idle";
  }
}
