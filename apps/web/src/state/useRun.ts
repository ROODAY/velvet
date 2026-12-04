import { useCallback } from "react";
import type { Command } from "../core/generated/Command";
import { useSnack } from "../tasks/Snackbar";
import { useEngine } from "./EngineProvider";

/** Runs a core command; a failure shows its message in the snackbar and resolves undefined. */
export function useRun() {
  const engine = useEngine();
  const snack = useSnack();
  return useCallback(
    async <R = unknown,>(command: Command): Promise<R | undefined> => {
      if (!engine) return undefined;
      try {
        return await engine.call<R>({ op: "exec", command });
      } catch (e) {
        snack(e instanceof Error ? e.message : String(e));
        return undefined;
      }
    },
    [engine, snack],
  );
}
