import { useEffect, useState } from "react";
import { CircularProgress, IconButton, Tooltip } from "@mui/material";
import { localTz, relativeTime } from "../lib/dateLabels";
import type { SyncState } from "../engine/rpc";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { Icon } from "./Icon";

/** The one-line description of a sync state (also the top-bar button's tooltip and accessible name). */
export function syncText(s: SyncState, nowMs: number): string {
  switch (s.status) {
    case "syncing":
      return "Syncing";
    case "offline":
      return "Offline. Changes will sync when you're back online";
    case "rejected":
      return "This sync key was rejected";
    case "unknown_account":
      return "This server doesn't have your account";
    case "history_mismatch":
      return "This server's tasks don't match this device's. Choose which to keep.";
    case "upload_pending":
      return `This device's upload to ${hostOf(s.pendingUpload ?? null)} hasn't finished. Retry it, or use the server's tasks.`;
    case "local":
      return "Sync is off on this device";
    case "idle":
      return s.lastSyncedMs === null ? "Not synced yet" : `Synced ${relativeTime(s.lastSyncedMs, nowMs, localTz())}`;
  }
}

/** A sync state that needs the person to act, shown in red. */
export const syncNeedsAction = (s: SyncState): boolean =>
  s.status === "rejected" || s.status === "unknown_account" || s.status === "history_mismatch" || s.status === "upload_pending";

/** The host of a server URL, for messages ("another server" when unknown). */
function hostOf(server: string | null): string {
  if (server === null) return "another server";
  try {
    return new URL(server).host;
  } catch {
    return server;
  }
}

/** Re-renders every `ms` so relative times stay fresh. */
export function useNow(ms = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

/** Top-bar sync indicator: a spinner while syncing, offline and error icons, else a quiet cloud. Click syncs now. */
export function SyncStatus() {
  const engine = useEngine();
  const state = useSyncState();
  const now = useNow();
  if (state.status === "local") return null; // local only: no sync button at all
  const text = syncText(state, now);
  const icon =
    state.status === "syncing" ? (
      <CircularProgress size={20} color="inherit" aria-hidden="true" />
    ) : state.status === "offline" ? (
      <Icon name="cloud_off" />
    ) : syncNeedsAction(state) ? (
      <Icon name="error" />
    ) : state.lastSyncedMs === null ? (
      <Icon name="cloud" />
    ) : (
      <Icon name="cloud_done" />
    );
  return (
    <Tooltip title={text}>
      <IconButton
        aria-label={text}
        onClick={() => void engine?.call({ op: "sync" }).catch((e: unknown) => console.error("sync failed", e))}
        sx={{ color: syncNeedsAction(state) ? "error.main" : "text.secondary" }}
      >
        {icon}
      </IconButton>
    </Tooltip>
  );
}
