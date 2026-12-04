import {
  EngineError,
  type Event,
  type FromWorker,
  type RequestBody,
  type SyncState,
  type ToWorker,
  isResponse,
} from "./rpc";

export interface EngineClient {
  call<R = unknown>(req: RequestBody): Promise<R>;
  /** Subscribes to worker events; returns the unsubscribe function. */
  on(cb: (e: Event) => void): () => void;
  /** The latest sync state the worker reported. */
  readonly syncState: SyncState;
}

export async function connectEngine(): Promise<EngineClient> {
  const worker = new SharedWorker(new URL("./worker.ts", import.meta.url), {
    type: "module",
    name: "prio-engine",
  });
  const port = worker.port;
  const send = (m: ToWorker | (RequestBody & { id: number })) => port.postMessage(m);

  let nextId = 1;
  const pending = new Map<number, { resolve: (v: never) => void; reject: (e: unknown) => void }>();
  const listeners = new Set<(e: Event) => void>();
  let syncState: SyncState = { status: "idle", lastSyncedMs: null };

  port.onmessage = (m: MessageEvent<FromWorker>) => {
    const msg = m.data;
    if (isResponse(msg)) {
      const p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      if (msg.ok) p.resolve(msg.result as never);
      else p.reject(new EngineError(msg.error));
      return;
    }
    if (msg.type === "sync") syncState = msg.state;
    for (const cb of [...listeners]) cb(msg);
  };
  worker.onerror = (e) => {
    const err = new Error(`engine worker failed: ${e.message}`);
    for (const p of pending.values()) p.reject(err);
    pending.clear();
  };
  port.start();

  const reportVisibility = () => {
    const visible = document.visibilityState === "visible";
    send({ type: "visibility", visible });
    if (visible) send({ id: nextId++, op: "poke", reason: "focus" });
  };
  document.addEventListener("visibilitychange", reportVisibility);
  window.addEventListener("pagehide", () => send({ type: "visibility", visible: false }));
  send({ type: "visibility", visible: document.visibilityState === "visible" });

  return {
    call<R>(req: RequestBody): Promise<R> {
      const id = nextId++;
      return new Promise<R>((resolve, reject) => {
        pending.set(id, { resolve: resolve as (v: never) => void, reject });
        send({ ...req, id } as ToWorker);
      });
    },
    on(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    get syncState() {
      return syncState;
    },
  };
}

let shared: Promise<EngineClient> | undefined;

/** One client per page. */
export function getEngine(): Promise<EngineClient> {
  shared ??= connectEngine();
  return shared;
}
