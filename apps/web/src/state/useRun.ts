import { useCallback } from "react";
import type { Command } from "../core/generated/Command";
import { useHideUndo, useSnack } from "../tasks/Snackbar";
import { useEngine } from "./EngineProvider";
import { errorText } from "../lib/errorText";

/** Runs a core command, taking a showing Undo button away; a failure shows its message in the snackbar and resolves undefined (`failed` gets the error first). `taskId`: the id an AddTask gives its task. */
export function useRun() {
  const engine = useEngine();
  const snack = useSnack();
  const hideUndo = useHideUndo();
  return useCallback(
    async <R = unknown,>(command: Command, failed?: (e: unknown) => void, taskId?: string): Promise<R | undefined> => {
      if (!engine) return undefined;
      hideUndo();
      try {
        const out = await engine.call<R>({ op: "exec", command, taskId });
        // Again: the command before this one may have answered, and shown its button, since.
        hideUndo();
        return out;
      } catch (e) {
        failed?.(e);
        snack(errorText(e));
        return undefined;
      }
    },
    [engine, snack, hideUndo],
  );
}
