import {
  EngineBusyError,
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

const HEARTBEAT_MS = 30_000;

type Endpoint = {
  post(m: ToWorker): void;
  onmessage: ((m: FromWorker) => void) | null;
  onerror: ((message: string) => void) | null;
};

function sharedEndpoint(): Endpoint {
  const worker = new SharedWorker(new URL("./worker.ts", import.meta.url), { type: "module", name: "velvet-engine" });
  const ep: Endpoint = { post: (m) => worker.port.postMessage(m), onmessage: null, onerror: null };
  worker.port.onmessage = (m: MessageEvent<FromWorker>) => ep.onmessage?.(m.data);
  worker.onerror = (e) => ep.onerror?.(e.message);
  worker.port.start();
  return ep;
}

function dedicatedEndpoint(): Endpoint {
  const worker = new Worker(new URL("./dedicated-worker.ts", import.meta.url), { type: "module", name: "velvet-engine" });
  const ep: Endpoint = { post: (m) => worker.postMessage(m), onmessage: null, onerror: null };
  worker.onmessage = (m: MessageEvent<FromWorker>) => ep.onmessage?.(m.data);
  worker.onerror = (e) => ep.onerror?.(e.message);
  return ep;
}

async function connectEngine(): Promise<EngineClient> {
  const fallback = typeof SharedWorker === "undefined";
  const ep = fallback ? dedicatedEndpoint() : sharedEndpoint();

  let nextId = 1;
  let failure: Error | null = null;
  const pending = new Map<number, { resolve: (v: never) => void; reject: (e: unknown) => void }>();
  const listeners = new Set<(e: Event) => void>();
  let syncState: SyncState = { status: "idle", lastSyncedMs: null };

  const fail = (err: Error) => {
    failure ??= err;
    for (const p of pending.values()) p.reject(err);
    pending.clear();
  };

  // The fallback worker answers first with ready or locked.
  const handshake = fallback
    ? new Promise<void>((resolve, reject) => {
        ep.onerror = (msg) => reject(new Error(`engine worker failed: ${msg}`));
        ep.onmessage = (msg) => {
          if ("type" in msg && msg.type === "ready") resolve();
          else if ("type" in msg && msg.type === "locked") reject(new EngineBusyError());
          else if ("type" in msg && msg.type === "error") reject(new Error(`engine worker failed: ${msg.message}`));
          else if ("type" in msg && msg.type === "sync") syncState = msg.state;
        };
      })
    : Promise.resolve();
  if (fallback) await handshake;

  ep.onmessage = (msg) => {
    if (isResponse(msg)) {
      const p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      if (msg.ok) p.resolve(msg.result as never);
      else p.reject(new EngineError(msg.error));
      return;
    }
    if (msg.type === "ready" || msg.type === "locked" || msg.type === "error") return;
    if (msg.type === "sync") syncState = msg.state;
    for (const cb of [...listeners]) cb(msg);
  };
  ep.onerror = (message) => fail(new Error(`engine worker failed: ${message}`));

  const visible = () => document.visibilityState === "visible";
  document.addEventListener("visibilitychange", () => {
    ep.post({ type: "visibility", visible: visible() });
    if (visible()) ep.post({ id: nextId++, op: "poke", reason: "focus" });
  });
  window.addEventListener("pagehide", () => ep.post({ type: "close" }));
  window.addEventListener("pageshow", () => ep.post({ type: "visibility", visible: visible() }));
  setInterval(() => ep.post({ type: "heartbeat", visible: visible() }), HEARTBEAT_MS);
  ep.post({ type: "visibility", visible: visible() });
  if (visible()) ep.post({ id: nextId++, op: "poke", reason: "focus" });

  return {
    call<R>(req: RequestBody): Promise<R> {
      if (failure) return Promise.reject(failure);
      const id = nextId++;
      return new Promise<R>((resolve, reject) => {
        pending.set(id, { resolve: resolve as (v: never) => void, reject });
        ep.post({ ...req, id } as ToWorker);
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
