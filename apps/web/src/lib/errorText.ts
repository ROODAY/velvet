import { EngineError } from "../engine/rpc";

/** Capitalises a core message and ends it with a full stop (unless it already ends in . ! or ?). */
export function sentence(s: string): string {
  if (s === "") return s;
  const t = s.charAt(0).toUpperCase() + s.slice(1);
  return /[.!?]$/.test(t) ? t : `${t}.`;
}

/** A failed core call as text for the person: `invalid_input` messages (raw lowercase fragments) read as a sentence; others keep their message. */
export function errorText(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  return e instanceof EngineError && e.kind === "invalid_input" ? sentence(m) : m;
}
