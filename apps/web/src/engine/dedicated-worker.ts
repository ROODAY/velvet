// Fallback for browsers without SharedWorker: one dedicated worker per tab, and only the tab
// holding the Web Lock `prio-engine` gets a running engine. Others report `locked`.
import { createEngineHost } from "./core";
import type { Handshake, ToWorker } from "./rpc";

declare const self: {
  postMessage(m: unknown): void;
  onmessage: ((m: MessageEvent<ToWorker>) => void) | null;
};

const say = (m: Handshake) => self.postMessage(m);

void navigator.locks.request("prio-engine", { ifAvailable: true }, (lock) => {
  if (!lock) {
    say({ type: "locked" });
    return;
  }
  say({ type: "ready" });
  const handle = createEngineHost().attach({ postMessage: (m) => self.postMessage(m) });
  self.onmessage = (m) => handle(m.data);
  return new Promise<never>(() => {}); // hold the lock until the worker is terminated
});
