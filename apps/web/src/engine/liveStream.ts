// The live channel: a server-sent-events stream from velvet-server (`GET <server>/push/events`) that says "something
// changed, sync now". It carries no data, only `event: sync` frames and keep-alive comments. It runs in the engine
// worker while a tab is visible; a missed event costs nothing, the 60 s timer's sync catches up.

const BACKOFF_START_MS = 1000;
const BACKOFF_MAX_MS = 60_000;
const JITTER = 0.2;
/** A stream that stays up this long was healthy: the next failure starts the backoff over. */
const STABLE_MS = 60_000;
/**
 * A stream that sends nothing for this long is dead (the server's keep-alive comment comes every 25 s): a proxy or a
 * sleeping network can hold a connection open that no longer reaches the server, and `fetch` never says so.
 */
const IDLE_MS = 60_000;

export interface LiveStreamDeps {
  fetch: typeof fetch;
  /** One `sync` event. */
  onSync: () => void;
  /** The server refused the session (401): no reconnect until the next `start`. */
  onUnauthorized: () => void;
  random?: () => number;
  setTimeout?: typeof setTimeout;
}

export interface LiveStream {
  /** Opens the stream for this session (closing a previous one). */
  start(server: string, token: string): void;
  /** Closes the stream and cancels a pending reconnect. */
  stop(): void;
}

export function createLiveStream(deps: LiveStreamDeps): LiveStream {
  const random = deps.random ?? Math.random;
  const later = deps.setTimeout ?? setTimeout;
  // Bumped by every start and stop: what an older run still has in flight does nothing.
  let run = 0;
  let abort: AbortController | null = null;
  let reconnect: ReturnType<typeof setTimeout> | undefined;

  function halt() {
    run++;
    abort?.abort();
    abort = null;
    clearTimeout(reconnect);
    reconnect = undefined;
  }

  // The timers of one connection are its own: a stale run cleans up only after itself.
  async function connect(id: number, server: string, token: string, attempt: number) {
    const ctl = new AbortController();
    abort = ctl;
    let retry = true;
    let up = attempt;
    let stable: ReturnType<typeof setTimeout> | undefined;
    let idle: ReturnType<typeof setTimeout> | undefined;
    let closeBody: (() => void) | undefined;
    // Armed before the fetch (a connection that never answers) and by every chunk.
    const watch = () => {
      clearTimeout(idle);
      idle = later(() => {
        ctl.abort();
        closeBody?.();
      }, IDLE_MS);
    };
    try {
      watch();
      const res = await deps.fetch(`${server.replace(/\/+$/, "")}/push/events`, {
        headers: { authorization: `Bearer ${token}`, accept: "text/event-stream" },
        cache: "no-store",
        signal: ctl.signal,
      });
      if (id !== run) {
        res.body?.cancel().catch(() => undefined);
        return;
      }
      if (res.status === 401) {
        retry = false;
        deps.onUnauthorized();
      } else if (res.status === 404) {
        retry = false; // the operator turned the channel off
      } else if (res.ok && res.body) {
        stable = later(() => {
          if (id === run) up = 0;
        }, STABLE_MS);
        // Changes made while the stream was down: one sync, as if an event had come.
        if (attempt > 0) deps.onSync();
        await read(id, res.body, watch, (f) => (closeBody = f));
      } else {
        res.body?.cancel().catch(() => undefined);
      }
    } catch {
      // A network error or the abort of stop(): the checks below tell which.
    } finally {
      clearTimeout(stable);
      clearTimeout(idle);
    }
    if (id !== run || !retry) return;
    const base = Math.min(BACKOFF_MAX_MS, BACKOFF_START_MS * 2 ** up);
    const delay = base * (1 + (random() * 2 - 1) * JITTER);
    reconnect = later(() => {
      if (id === run) void connect(id, server, token, up + 1);
    }, delay);
  }

  async function read(id: number, body: ReadableStream<Uint8Array>, watch: () => void, onReader: (close: () => void) => void) {
    const reader = body.getReader();
    onReader(() => void reader.cancel().catch(() => undefined));
    const decoder = new TextDecoder();
    let buffer = "";
    let event = "";
    const line = (l: string) => {
      if (l === "") {
        if (event === "sync") deps.onSync();
        event = "";
      } else if (l.startsWith("event:")) event = l.slice(6).trim();
    };
    try {
      for (;;) {
        watch();
        const { done, value } = await reader.read();
        if (done || id !== run) return;
        buffer += decoder.decode(value, { stream: true });
        const lines = buffer.split("\n");
        buffer = lines.pop() ?? "";
        for (const l of lines) {
          line(l.endsWith("\r") ? l.slice(0, -1) : l);
          if (id !== run) return;
        }
      }
    } finally {
      reader.cancel().catch(() => undefined);
    }
  }

  return {
    start(server, token) {
      halt();
      void connect(run, server, token, 0);
    },
    stop: halt,
  };
}
