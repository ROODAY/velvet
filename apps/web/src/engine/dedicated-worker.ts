// Fallback for browsers without SharedWorker: one dedicated worker per tab, and only the tab
// holding the Web Lock `velvet-engine` gets a running engine. Others report `locked`.
import { createEngineHost } from "./core";
import type { Handshake, ToWorker } from "./rpc";

declare const self: {
  postMessage(m: unknown): void;
  onmessage: ((m: MessageEvent<ToWorker>) => void) | null;
};

const say = (m: Handshake) => self.postMessage(m);

const RETRY_MS = 3000;

async function run(): Promise<void> {
  const host = createEngineHost();
  try {
    await host.ready;
  } catch (e) {
    startupFailed(e); // `error` instead of `ready`; returning releases the lock
    return;
  }
  say({ type: "ready" });
  const handle = host.attach({ postMessage: (m) => self.postMessage(m) });
  self.onmessage = (m) => handle(m.data);
  return new Promise<never>(() => {}); // hold the lock until the worker is terminated
}

const isAbort = (e: unknown) => e instanceof DOMException && e.name === "AbortError";

function startupFailed(e: unknown) {
  console.error("velvet worker: failed to start", e);
  say({ type: "error", message: e instanceof Error ? e.message : String(e) });
}

// After a reload the previous page's worker may still hold the lock for a moment, so when it is
// not free right away, keep waiting for it (up to RETRY_MS) before reporting `locked`.
void navigator.locks
  .request("velvet-engine", { ifAvailable: true }, (lock) => {
    if (lock) return run();
    const abort = new AbortController();
    const timer = setTimeout(() => abort.abort(), RETRY_MS);
    navigator.locks
      .request("velvet-engine", { signal: abort.signal }, () => {
        clearTimeout(timer);
        return run();
      })
      .catch((e: unknown) => {
        // Only the timeout's abort means another tab still holds the lock.
        if (isAbort(e)) say({ type: "locked" });
        else startupFailed(e);
      });
  })
  .catch(startupFailed);
