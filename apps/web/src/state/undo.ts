import type { CommandOutput } from "../core/generated/CommandOutput";
import type { EngineClient } from "../engine/client";

/** Undoes the last change. The core only undoes what hasn't synced yet: when nothing was undone, says so. */
export async function undoLast(engine: Pick<EngineClient, "call">, say: (message: string) => void): Promise<void> {
  try {
    const out = await engine.call<CommandOutput>({ op: "exec", command: "Undo" });
    if (typeof out === "object" && "Undone" in out && out.Undone) return;
  } catch (e) {
    console.error("undo failed", e);
  }
  say("Couldn't undo");
}
