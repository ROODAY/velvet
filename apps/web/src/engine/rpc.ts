import type { Command } from "../core/generated/Command";
import type { ErrorBody } from "../core/generated/ErrorBody";
import type { Reminder } from "../core/generated/Reminder";
import type { ListKey } from "../core/generated/ListKey";
import type { JoinCheck } from "../core/generated/JoinCheck";
import type { JoinMode } from "../core/generated/JoinMode";

/** `welcome`: nothing chosen yet. `local`: this device only, no sync. `synced`: has a sync key. */
export type DeviceMode = "welcome" | "local" | "synced";

export type SyncState = {
  status: "idle" | "syncing" | "offline" | "rejected" | "local";
  lastSyncedMs: number | null;
};

export type { JoinCheck, JoinMode };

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
  | { op: "setKey"; key: string }
  /** Turns sync off on this device: forgets the key, keeps the tasks and `lastClientId`, and sets the mode to local. */
  | { op: "clearKey" }
  | { op: "deviceMode" }
  /** Welcome's "Use on this device only". */
  | { op: "setLocalOnly" }
  /** Whether joining `key` needs a question (resolves to a `JoinCheck`). */
  | { op: "checkJoin"; key: string }
  /** Joins `key`; the key is stored only after success, for every mode. `mode` is null when no question was asked. */
  | { op: "join"; key: string; mode: JoinMode | null }
  | { op: "keyInfo" }
  /** The stored sync key itself (the secret), for the Settings "Show key" panel; null when there is none. */
  | { op: "showKey" }
  | { op: "generateKey" }
  | { op: "poke"; reason: "focus" | "edit" }
  /** Test-only (e2e builds): the next `join` fails once with an injected error. */
  | { op: "testFailNextJoin" }
  /** Test-only (reached through the `?test=1` hook): shifts the worker's notion of now; null restores the real clock. */
  | { op: "testNow"; ms: number | null }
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

const ERROR_KINDS: readonly ErrorBody["kind"][] = ["invalid_input", "not_found", "duplicate_list_name", "sync_unreachable", "sync_rejected", "storage", "corrupt"];

/** Parses the JSON body wasm errors carry; anything else (including an unknown `kind`) becomes a `storage` error. */
export function toErrorBody(e: unknown): ErrorBody {
  const message = e instanceof Error ? e.message : String(e);
  try {
    const parsed = JSON.parse(message) as Partial<ErrorBody>;
    if (typeof parsed.kind === "string" && ERROR_KINDS.includes(parsed.kind) && typeof parsed.message === "string") {
      return parsed as ErrorBody;
    }
  } catch {
    // not JSON
  }
  return { kind: "storage", message };
}
