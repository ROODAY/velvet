// The sync at the worker's start. A sync derives the encryption key, which keeps the worker from answering reads
// meanwhile, so it waits until the first view was answered; and what asks for one until then (the worker's own start,
// the page's focus) gets that one sync, not one each.

const STARTUP_WAIT_MS = 1500;

export interface StartupSync {
  /** A sync nobody asked for by hand: runs now, or is part of the startup sync while that still waits. */
  request(): void;
  /** A page got its tasks: the startup sync can run. */
  viewed(): void;
  /** A sync runs anyway, in the startup sync's place. */
  done(): void;
}

/** `sync` runs once by itself: after the first view, or after a moment when no page asks for one (the welcome screen). */
export function createStartupSync(sync: () => void): StartupSync {
  let waiting = true;
  const done = () => {
    waiting = false;
    clearTimeout(timer);
  };
  const viewed = () => {
    if (!waiting) return;
    done();
    sync();
  };
  const timer = setTimeout(viewed, STARTUP_WAIT_MS);
  return {
    request: () => {
      if (!waiting) sync();
    },
    viewed,
    done,
  };
}
