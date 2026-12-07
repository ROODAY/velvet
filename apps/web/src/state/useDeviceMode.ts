import { useCallback, useEffect, useState } from "react";
import type { DeviceMode } from "../engine/rpc";
import { useEngine, useSyncState } from "./EngineProvider";

/**
 * This device's mode: `undefined` while it is being read. Re-reads whenever the worker reports a sync state
 * (every change of key or mode comes with one), and on `refresh`.
 */
export function useDeviceMode(): { mode: DeviceMode | undefined; error: Error | null; refresh(): void } {
  const engine = useEngine();
  const syncState = useSyncState();
  const [mode, setMode] = useState<DeviceMode | undefined>(undefined);
  const [error, setError] = useState<Error | null>(null);
  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((t) => t + 1), []);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<DeviceMode>({ op: "deviceMode" }).then(
      (m) => {
        if (stale) return;
        setError(null);
        setMode(m);
      },
      (e: unknown) => {
        if (!stale) setError(e instanceof Error ? e : new Error(String(e)));
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, syncState, tick]);

  return { mode, error, refresh };
}
