import { EngineError } from "../engine/rpc";

/** Capitalises a core message and ends it with a full stop (unless it already ends in . ! or ?). */
export function sentence(s: string): string {
  if (s === "") return s;
  const t = s.charAt(0).toUpperCase() + s.slice(1);
  return /[.!?]$/.test(t) ? t : `${t}.`;
}

/** A `not_found` error, said for the person: the task or list was there when the page showed it. */
export const TASK_GONE = "This task no longer exists. It may have been deleted on another device.";
export const LIST_GONE = "This list no longer exists. It may have been deleted on another device.";
export const TAG_GONE = "This tag no longer exists. It may have been deleted on another device.";

/** Whether the task `id` itself is what a `not_found` error is about. */
export const isTaskGone = (e: unknown, id: string): boolean => e instanceof EngineError && e.kind === "not_found" && e.message === `not found: task ${id}`;

/**
 * A failed core call as text for the person: `invalid_input` messages (raw lowercase fragments) read as a sentence;
 * `not_found` says what is gone (the core's message names a task as "not found: task <id>", a tag as "not found: tag <name>", else a list); others keep
 * their message.
 */
export function errorText(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  if (e instanceof EngineError && e.kind === "not_found") return m.startsWith("not found: task ") ? TASK_GONE : m.startsWith("not found: tag ") ? TAG_GONE : LIST_GONE;
  return e instanceof EngineError && e.kind === "invalid_input" ? sentence(m) : m;
}
