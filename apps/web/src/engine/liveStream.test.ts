import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createLiveStream } from "./liveStream";

/** A response whose body the test feeds and ends by hand. */
function openStream() {
  let ctl!: ReadableStreamDefaultController<Uint8Array>;
  const body = new ReadableStream<Uint8Array>({ start: (c) => (ctl = c) });
  const enc = new TextEncoder();
  return {
    res: new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } }),
    send: (text: string) => ctl.enqueue(enc.encode(text)),
    end: () => ctl.close(),
  };
}

const flush = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

describe("liveStream", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function setup(responses: (() => Response | Promise<Response>)[], random = () => 0.5) {
    const calls: { url: string; init: RequestInit }[] = [];
    const fetchFn = vi.fn((url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init: init ?? {} });
      const next = responses.shift();
      if (!next) return Promise.reject(new TypeError("no more responses"));
      return Promise.resolve(next());
    });
    const onSync = vi.fn();
    const onUnauthorized = vi.fn();
    const stream = createLiveStream({ fetch: fetchFn as unknown as typeof fetch, onSync, onUnauthorized, random });
    return { stream, fetchFn, calls, onSync, onUnauthorized };
  }

  it("calls onSync per sync event, ignores comments", async () => {
    const s = openStream();
    const t = setup([() => s.res]);
    t.stream.start("http://srv.test/", "tok");
    await flush();
    expect(t.calls[0]?.url).toBe("http://srv.test/push/events");
    expect((t.calls[0]?.init.headers as Record<string, string>).authorization).toBe("Bearer tok");
    s.send(": k\n\n");
    s.send("event: sync\ndata:\n\n");
    // A frame split across chunks, with CRLF.
    s.send("event: sy");
    s.send("nc\r\ndata:\r\n\r\n");
    s.send("event: other\n\n");
    await flush();
    expect(t.onSync).toHaveBeenCalledTimes(2);
    t.stream.stop();
  });

  it("reconnects with backoff 1s, 2s, 4s… capped at 60s", async () => {
    const closed = () => {
      const s = openStream();
      s.end();
      return s.res;
    };
    const t = setup(Array.from({ length: 12 }, () => closed));
    t.stream.start("http://srv.test", "tok");
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(1);
    const waits = [1000, 2000, 4000, 8000, 16000, 32000, 60000, 60000];
    let n = 1;
    for (const w of waits) {
      await vi.advanceTimersByTimeAsync(w - 1);
      await flush();
      expect(t.fetchFn).toHaveBeenCalledTimes(n);
      await vi.advanceTimersByTimeAsync(1);
      await flush();
      n++;
      expect(t.fetchFn).toHaveBeenCalledTimes(n);
    }
    t.stream.stop();
  });

  it("jitters the wait by at most 20 %", async () => {
    for (const [r, wait] of [
      [0, 800],
      [1, 1200],
    ] as const) {
      const s = openStream();
      s.end();
      const t = setup([() => s.res, () => openStream().res], () => r);
      t.stream.start("http://srv.test", "tok");
      await flush();
      await vi.advanceTimersByTimeAsync(wait - 1);
      expect(t.fetchFn).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1);
      await flush();
      expect(t.fetchFn).toHaveBeenCalledTimes(2);
      t.stream.stop();
    }
  });

  it("starts the backoff over after a stream stayed up 60 s", async () => {
    const t = setup([
      () => new Response("", { status: 503 }),
      () => new Response("", { status: 503 }),
      () => stable.res,
      () => openStream().res,
    ]);
    const stable = openStream();
    t.stream.start("http://srv.test", "tok");
    await flush();
    await vi.advanceTimersByTimeAsync(1000); // retry after 1 s
    await vi.advanceTimersByTimeAsync(2000); // and after 2 s: the stable stream
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(30_000);
    stable.send(": k\n\n");
    await flush();
    await vi.advanceTimersByTimeAsync(31_000);
    stable.end();
    await flush();
    await vi.advanceTimersByTimeAsync(1000); // 1 s again, not 4 s
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(4);
    t.stream.stop();
  });

  it("drops a stream that goes silent for 60 s and reconnects", async () => {
    const quiet = openStream();
    const t = setup([() => quiet.res, () => openStream().res]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    await vi.advanceTimersByTimeAsync(25_000);
    quiet.send(": k\n\n"); // a keep-alive resets the clock
    await flush();
    await vi.advanceTimersByTimeAsync(59_000);
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1000 + 1000); // silent 60 s, then the first backoff
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(2);
    t.stream.stop();
  });

  it("syncs once after a reconnect, not after the first connect", async () => {
    const first = openStream();
    const t = setup([() => first.res, () => openStream().res]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    expect(t.onSync).not.toHaveBeenCalled();
    first.end();
    await flush();
    await vi.advanceTimersByTimeAsync(1000);
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(2);
    expect(t.onSync).toHaveBeenCalledTimes(1);
    t.stream.stop();
  });

  it("a second start aborts the first stream and opens exactly one new one", async () => {
    const t = setup([() => openStream().res, () => openStream().res]);
    t.stream.start("http://srv.test", "a");
    await flush();
    const first = t.calls[0]?.init.signal;
    t.stream.start("http://srv.test", "b");
    await flush();
    expect(first?.aborted).toBe(true);
    expect(t.fetchFn).toHaveBeenCalledTimes(2);
    expect(t.calls[1]?.init.signal?.aborted).toBe(false);
    expect((t.calls[1]?.init.headers as Record<string, string>).authorization).toBe("Bearer b");
    t.stream.stop();
  });

  it("drops a connection that never answers after 60 s", async () => {
    const t = setup([() => new Promise<Response>(() => undefined) as unknown as Response, () => openStream().res]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    await vi.advanceTimersByTimeAsync(61_000);
    await flush();
    expect(t.calls[0]?.init.signal?.aborted).toBe(true);
  });

  it("401 calls onUnauthorized once and stops", async () => {
    const t = setup([() => new Response("", { status: 401 })]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(t.onUnauthorized).toHaveBeenCalledTimes(1);
    expect(t.fetchFn).toHaveBeenCalledTimes(1);
  });

  it("404 stops without reconnecting", async () => {
    const t = setup([() => new Response("", { status: 404 })]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(t.fetchFn).toHaveBeenCalledTimes(1);
    expect(t.onUnauthorized).not.toHaveBeenCalled();
  });

  it("a later start connects again after a 401", async () => {
    const t = setup([() => new Response("", { status: 401 }), () => openStream().res]);
    t.stream.start("http://srv.test", "old");
    await flush();
    t.stream.start("http://srv.test", "new");
    await flush();
    expect(t.fetchFn).toHaveBeenCalledTimes(2);
    t.stream.stop();
  });

  it("stop() aborts the fetch and cancels a pending reconnect", async () => {
    const s = openStream();
    const t = setup([() => s.res, () => openStream().res]);
    t.stream.start("http://srv.test", "tok");
    await flush();
    const signal = t.calls[0]?.init.signal;
    expect(signal?.aborted).toBe(false);
    t.stream.stop();
    expect(signal?.aborted).toBe(true);
    s.send("event: sync\n\n");
    await flush();
    expect(t.onSync).not.toHaveBeenCalled();

    // A pending reconnect is cancelled too.
    const failing = setup([() => new Response("", { status: 503 }), () => openStream().res]);
    failing.stream.start("http://srv.test", "tok");
    await flush();
    failing.stream.stop();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(failing.fetchFn).toHaveBeenCalledTimes(1);
  });
});
