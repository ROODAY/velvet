import { useSyncExternalStore } from "react";
import type { ListKey } from "../core/generated/ListKey";
import { listId } from "../lib/listKey";

/** A request to open one task's inline editor, made by a clicked notification; the list card that shows the task takes it. */
export type OpenRequest = { id: string; list: string };

const REQUEST_TTL_MS = 5000;

let pending: OpenRequest | null = null;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

/** `onExpire` runs when no card took the request in time (the task is completed, deleted or not shown). */
export function requestOpenTask(id: string, list: ListKey, onExpire?: () => void): void {
  const req: OpenRequest = { id, list: listId(list) };
  pending = req;
  emit();
  // A request nobody can take (the task is gone or completed) must not open an editor later.
  setTimeout(() => {
    if (pending !== req) return;
    clearOpenRequest(req);
    onExpire?.();
  }, REQUEST_TTL_MS);
}

/** Called by the card that took the request (or found it expired). */
export function clearOpenRequest(req: OpenRequest): void {
  if (pending !== req) return;
  pending = null;
  emit();
}

export function useOpenRequest(): OpenRequest | null {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => pending,
  );
}
