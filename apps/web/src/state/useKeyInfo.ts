import { useCallback, useEffect, useState } from "react";
import type { KeyInfo } from "../core/generated/KeyInfo";
import { useEngine, useSyncState } from "./EngineProvider";

/**
 * Whether a sync key is stored: `undefined` while that is being read, `null` when there is none.
 * Re-reads whenever the worker's sync status changes (setKey and clearKey both change it, and the first status
 * may arrive before or after a key is stored).
 */
export function useKeyInfo(): { info: KeyInfo | null | undefined; error: Error | null; refresh(): void } {
  const engine = useEngine();
  const status = useSyncState().status;
  const [info, setInfo] = useState<KeyInfo | null | undefined>(undefined);
  const [error, setError] = useState<Error | null>(null);
  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((t) => t + 1), []);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<KeyInfo | null>({ op: "keyInfo" }).then(
      (k) => {
        if (stale) return;
        setError(null);
        setInfo(k);
      },
      (e: unknown) => {
        if (!stale) setError(e instanceof Error ? e : new Error(String(e)));
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, status, tick]);

  return { info, error, refresh };
}
