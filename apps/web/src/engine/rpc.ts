import type { Command } from "../core/generated/Command";
import type { ErrorBody } from "../core/generated/ErrorBody";
import type { ListKey } from "../core/generated/ListKey";

export type SyncState = {
  status: "idle" | "syncing" | "offline" | "rejected" | "nokey";
  lastSyncedMs: number | null;
};

export type Request = { id: number } & (
  | { op: "exec"; command: Command }
  | { op: "lists" }
  | { op: "listView"; key: ListKey }
  | { op: "allTasks"; keys: ListKey[] }
  | { op: "starred" }
  | { op: "task"; id: string }
  | { op: "reminders"; fromMs: number; toMs: number; allDayMinutes: number | null }
  | { op: "sync" }
  | { op: "setKey"; key: string }
  | { op: "clearKey" }
  | { op: "keyInfo" }
  | { op: "generateKey" }
  | { op: "poke"; reason: "focus" | "edit" }
);

/** A request as the caller writes it: the client assigns the id. */
export type RequestBody = Request extends infer R ? (R extends unknown ? Omit<R, "id"> : never) : never;

export type Event = { type: "change"; revision: number } | { type: "sync"; state: SyncState };

/** Page-to-worker message that is not a request: tab visibility, for the 60 s sync timer. */
export type VisibilityMessage = { type: "visibility"; visible: boolean };

export type ToWorker = Request | VisibilityMessage;

export type Response = { id: number } & ({ ok: true; result: unknown } | { ok: false; error: ErrorBody });

export type FromWorker = Response | Event;

export function isResponse(m: FromWorker): m is Response {
  return "id" in m;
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

/** Parses the JSON body wasm errors carry; anything else becomes a `storage` error. */
export function toErrorBody(e: unknown): ErrorBody {
  const message = e instanceof Error ? e.message : String(e);
  try {
    const parsed = JSON.parse(message) as Partial<ErrorBody>;
    if (typeof parsed.kind === "string" && typeof parsed.message === "string") {
      return parsed as ErrorBody;
    }
  } catch {
    // not JSON
  }
  return { kind: "storage", message };
}
