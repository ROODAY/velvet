import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getEngine, type EngineClient } from "../engine/client";
import { foldSyncState, type SyncState } from "../engine/rpc";
import { reuse } from "./reuse";

type EngineContextValue = { engine: EngineClient | null; error: Error | null };

const EngineContext = createContext<EngineContextValue | null>(null);
// On its own: it changes several times per sync, and every task row uses the engine.
const SyncStateContext = createContext<SyncState | null>(null);

export function EngineProvider({ children }: { children: ReactNode }) {
  const [engine, setEngine] = useState<EngineClient | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [syncState, setSyncState] = useState<SyncState>({ status: "idle", lastSyncedMs: null });
  // The last state rendered: a state that arrives on top of one never rendered (two in one batch, as a Cancel's settled
  // state and the "syncing" of the sync it starts) keeps that one's one-shot fields.
  const rendered = useRef(syncState);
  // A layout effect: it runs in the commit, so no worker message can land between the commit and this.
  useLayoutEffect(() => {
    rendered.current = syncState;
  }, [syncState]);

  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    getEngine().then(
      (e) => {
        if (cancelled) return;
        setEngine(e);
        setSyncState(e.syncState);
        off = e.on((ev) => {
          if (ev.type === "sync") setSyncState((prev) => foldSyncState(prev, ev.state, prev === rendered.current));
        });
      },
      (e: unknown) => {
        if (!cancelled) setError(e instanceof Error ? e : new Error(String(e)));
      },
    );
    return () => {
      cancelled = true;
      off?.();
    };
  }, []);

  // Memoised: consumers re-render only when one of the two really changes, not on every provider render.
  const value = useMemo(() => ({ engine, error }), [engine, error]);
  return (
    <EngineContext value={value}>
      <SyncStateContext value={syncState}>{children}</SyncStateContext>
    </EngineContext>
  );
}

function useEngineContext(): EngineContextValue {
  const ctx = useContext(EngineContext);
  if (!ctx) throw new Error("useEngine must be used inside EngineProvider");
  return ctx;
}

/** The engine client, or null until the worker connection is up. */
export function useEngine(): EngineClient | null {
  return useEngineContext().engine;
}

export function useSyncState(): SyncState {
  const state = useContext(SyncStateContext);
  if (!state) throw new Error("useSyncState must be used inside EngineProvider");
  return state;
}

export function useEngineError(): Error | null {
  return useEngineContext().error;
}

export type ViewResult<T> = { data: T | undefined; error: Error | null };

// The view fetches under way, in every component.
const loading = new Set<Promise<void>>();

/**
 * Resolves once no view is being fetched. The engine announces a change before it answers the command that made it, so
 * after a command this is when the views show what it did (or failed to load).
 */
export async function viewsLoaded(): Promise<void> {
  // Again while there are any: a change meanwhile makes a view drop the answer it was waiting for and ask anew.
  while (loading.size > 0) await Promise.all(loading);
}

// How many views have arrived, and which arrival each one's data came with.
let arrivals = 0;
const arrival = new WeakMap<object, number>();

/** The number of the last view that arrived, drawn yet or not. */
export const lastArrival = (): number => arrivals;

/** The number of the arrival that brought `data` (from `useView`). */
export const arrivalOf = (data: object): number => arrival.get(data) ?? 0;

/**
 * Fetches a view model and re-fetches it on every `change` event. What didn't change keeps its object (`reuse`).
 * `fetch` must be stable (module-level or `useCallback`); a new identity re-fetches.
 */
export function useView<T>(fetch: (c: EngineClient) => Promise<T>): ViewResult<T> {
  const engine = useEngine();
  const [state, setState] = useState<ViewResult<T>>({ data: undefined, error: null });

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    let seq = 0;
    const load = () => {
      const mine = ++seq;
      const done = fetch(engine).then(
        (data) => {
          if (stale || mine !== seq) return;
          const at = ++arrivals;
          setState((s) => {
            const next = s.data === undefined ? data : reuse(s.data, data);
            if (next !== s.data && typeof next === "object" && next !== null) arrival.set(next, at);
            return { data: next, error: null };
          });
        },
        (e: unknown) => {
          if (!stale && mine === seq) setState((s) => ({ data: s.data, error: e instanceof Error ? e : new Error(String(e)) }));
        },
      );
      loading.add(done);
      void done.then(() => loading.delete(done));
    };
    load();
    const off = engine.on((ev) => {
      if (ev.type === "change") load();
    });
    return () => {
      stale = true;
      off();
    };
  }, [engine, fetch]);

  return state;
}
