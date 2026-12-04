// The one engine for the origin, as a SharedWorker; every tab talks to it over a port.
import { createEngineHost } from "./core";
import type { ToWorker } from "./rpc";

declare const self: SharedWorkerGlobalScope;

const host = createEngineHost();

self.onconnect = (ev: MessageEvent) => {
  const port = ev.ports[0];
  const handle = host.attach(port);
  port.onmessage = (m: MessageEvent<ToWorker>) => handle(m.data);
  port.start();
};
