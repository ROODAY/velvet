import type { CommandOutput } from "../core/generated/CommandOutput";
import type { EngineClient } from "../engine/client";

/** Undoes the last change, synced or not, and says `done` if given. When nothing was undone (such as when it has changed elsewhere since), says so. */
export async function undoLast(engine: Pick<EngineClient, "call">, say: (message: string) => void, done?: string): Promise<void> {
  try {
    const out = await engine.call<CommandOutput>({ op: "exec", command: "Undo" });
    if (typeof out === "object" && "Undone" in out && out.Undone) {
      if (done !== undefined) say(done);
      return;
    }
  } catch (e) {
    console.error("undo failed", e);
  }
  say("Couldn't undo");
}
