import type { EngineClient } from "../engine/client";
import type { RepeatRule } from "../core/generated/RepeatRule";
import type { When } from "../core/generated/When";
import { errorText } from "../lib/errorText";

/**
 * Asks the core whether `rule` could be saved on a task with this date and deadline (nothing is written).
 * Resolves the core's message when it would refuse, else undefined; the repeat dialog shows it and stays open.
 */
export async function checkRepeat(engine: EngineClient | null, rule: RepeatRule, when: When, deadline: string | null): Promise<string | undefined> {
  try {
    await engine?.call({ op: "checkRepeat", rule, when, deadline });
    return undefined;
  } catch (e) {
    return errorText(e);
  }
}
