import { useEffect, useState } from "react";
import { CircularProgress, IconButton, Tooltip } from "@mui/material";
import { localTz, relativeTime } from "../lib/dateLabels";
import type { SyncState } from "../engine/rpc";
import { SERVER_INCOMPLETE } from "../engine/signin";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { Icon } from "./Icon";

/** The one-line description of a sync state (also the top-bar button's tooltip and accessible name). */
export function syncText(s: SyncState, nowMs: number): string {
  switch (s.status) {
    case "syncing":
      return "Syncing";
    case "offline":
      return "Offline. Changes will sync when you're back online";
    case "error":
      return "Couldn't sync. Velvet will try again.";
    case "rejected":
      return "The server refused this device's sync.";
    case "unknown_account":
      return "This server has no tasks for your account.";
    case "signed_out":
      return "Signed out. Sign in again to keep syncing.";
    case "email_unconfirmed":
      return "Confirm your email to start syncing. Your tasks are safe on this device.";
    case "rotation_in_progress":
      return "Sync paused: your encryption key is being replaced.";
    case "rotation_unfinished":
      return "Your last key replacement didn't finish. Cancel it to keep syncing.";
    case "disabled":
      return "This account is disabled. Ask the server's operator.";
    case "update_required":
      return "Update Velvet to keep syncing";
    case "moved":
      return "Velvet's server has moved. Reload this page to follow it.";
    case "server_incomplete":
      return SERVER_INCOMPLETE;
    case "history_mismatch":
      return "This server's tasks don't match this device's. Choose which to keep.";
    case "upload_pending":
      return `This device's upload to ${hostOf(s.pendingUpload ?? null)} hasn't finished. Use the server's tasks to keep syncing.`;
    case "local":
      return "Sync is off on this device";
    case "idle":
      return s.lastSyncedMs === null ? "Not synced yet" : `Synced ${relativeTime(s.lastSyncedMs, nowMs, localTz())}`;
  }
}

/** A sync state that needs the person's attention, shown in red. */
export const syncNeedsAction = (s: SyncState): boolean => {
  switch (s.status) {
    case "error":
    case "rejected":
    case "unknown_account":
    case "history_mismatch":
    case "server_incomplete":
    case "upload_pending":
    case "signed_out":
    case "email_unconfirmed":
    case "rotation_unfinished":
    case "disabled":
    case "update_required":
    case "moved":
      return true;
    case "idle":
    case "syncing":
    case "offline":
    case "local":
    case "rotation_in_progress":
      return false;
  }
};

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

/** Whether clicking the top-bar indicator opens Settings (where the person can act) instead of syncing. */
export const syncOpensSettings = (s: SyncState): boolean => s.status === "signed_out";

/**
 * Top-bar sync indicator: a spinner while syncing, offline and error icons, else a quiet cloud. Click syncs now, or,
 * signed out, opens Settings (`onSettings`) to sign in again.
 */
export function SyncStatus({ onSettings }: { onSettings(): void }) {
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
        onClick={() => {
          if (syncOpensSettings(state)) onSettings();
          else void engine?.call({ op: "sync" }).catch((e: unknown) => console.error("sync failed", e));
        }}
        sx={{ color: syncNeedsAction(state) ? "error.main" : "text.secondary" }}
      >
        {icon}
      </IconButton>
    </Tooltip>
  );
}
