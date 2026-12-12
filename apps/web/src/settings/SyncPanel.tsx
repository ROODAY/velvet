import { useEffect, useState } from "react";
import { Alert, Box, Button, CircularProgress, Typography } from "@mui/material";
import type { AccountState, RequestBody, ServerInfo, SyncState } from "../engine/rpc";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { CHOICES, REJOIN, SignInFlow, type SignInStart } from "../account/SignInFlow";
import { AccountDialog, removeDataMessage, ResendEmail } from "../account/AccountDialog";
import { CancelRotation } from "../account/KeyPanel";
import { syncNeedsAction, syncText, useNow } from "../app/SyncStatus";
import { ownSyncUrl } from "../lib/server";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { passwordErrorText } from "../account/PasswordPrompt";
import { ExportButton } from "./ImportExport";

const help = (mode: "KeepRemote" | "Merge") => CHOICES.find((c) => c.mode === mode)!.help;

const hostOf = (server: string) => {
  try {
    return new URL(server).host;
  } catch {
    return server;
  }
};

/** Runs one of the offers' account ops, with a busy flag and its error; resolves to its result (undefined on failure). */
function useOp() {
  const engine = useEngine();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async <T = unknown,>(body: RequestBody): Promise<T | undefined> => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      return await engine.call<T>(body);
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };
  return { ready: engine !== null, busy, error, run };
}

/**
 * After "This server's tasks don't match this device's": keep the server's tasks, merge both, or (on a device that
 * synced with an account before) add this device's changes onto the account's history. Keeping the server's tasks
 * removes this device's, including changes that never synced anywhere, so it needs a confirmation.
 *
 * With `pendingUpload` (an upload to another server hasn't finished; one to the account's own server is retried by
 * the next sync): keep the server's tasks. Merge would sync the replica the upload rebuilt, so it isn't offered.
 */
export function MismatchOffer({ pendingUpload = null, rejoin = false }: { pendingUpload?: string | null; rejoin?: boolean }) {
  const { ready, busy, error, run } = useOp();
  // (How many changes were added is said by the page's notice, from the sync state.)
  const addChanges = () => run({ op: "resolveSession", mode: "Rejoin" });
  const [confirming, setConfirming] = useState(false);
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
        <Button variant="outlined" disabled={!ready || busy} onClick={() => setConfirming(true)}>
          Use the server's tasks
        </Button>
        {pendingUpload === null && (
          <>
            <Button variant="outlined" disabled={!ready || busy} onClick={() => void run({ op: "resolveSession", mode: "Merge" })}>
              Merge
            </Button>
            {rejoin && (
              <Button variant="outlined" disabled={!ready || busy} onClick={() => void addChanges()}>
                {REJOIN.label}
              </Button>
            )}
          </>
        )}
      </Box>
      <Typography variant="body2" color="text.secondary">
        Use the server's tasks: {help("KeepRemote")}
        {pendingUpload === null && <> Merge: {help("Merge")}</>}
        {pendingUpload === null && rejoin && (
          <>
            {" "}
            {REJOIN.label}: {REJOIN.help}
          </>
        )}
      </Typography>
      {error && <Alert severity="error">{error}</Alert>}
      <ConfirmDialog
        open={confirming}
        title="Replace the tasks on this device?"
        message="This device's tasks will be removed and replaced with the server's. Changes made on this device that never synced will be lost."
        confirmLabel="Replace this device's tasks"
        destructive
        onConfirm={() => {
          setConfirming(false);
          void run({ op: "resolveSession", mode: "KeepRemote" });
        }}
        onClose={() => setConfirming(false)}
      />
    </Box>
  );
}

/** After "This server has no tasks for your account": upload this device's. */
function UploadOffer() {
  const { ready, busy, error, run } = useOp();
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1, alignItems: "flex-start" }}>
      <Button variant="outlined" disabled={!ready || busy} onClick={() => void run({ op: "uploadSession" })}>
        Upload this device's tasks
      </Button>
      {error && <Alert severity="error">{error}</Alert>}
    </Box>
  );
}

/** After "Prio's server has moved": reload to follow it; tasks that haven't synced stay only here. */
function MovedOffer() {
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1, alignItems: "flex-start" }}>
      <Typography variant="body2" color="text.secondary">
        Tasks on this device that haven't synced stay only here: export them first if you need them.
      </Typography>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
        <Button variant="outlined" onClick={() => location.reload()}>
          Reload
        </Button>
        <ExportButton />
      </Box>
    </Box>
  );
}

/** What the person can do about `state` (nothing for most states). */
function Offer({ state, account }: { state: SyncState; account: AccountState }) {
  switch (state.status) {
    case "history_mismatch":
      // Keyed by status: an open confirmation doesn't carry from one offer to the other.
      return <MismatchOffer key="history_mismatch" rejoin={account?.syncedBefore ?? false} />;
    case "upload_pending":
      return <MismatchOffer key="upload_pending" pendingUpload={state.pendingUpload ?? null} />;
    case "unknown_account":
      return <UploadOffer />;
    case "email_unconfirmed":
      return account === null ? null : <ResendEmail email={account.email} />;
    case "moved":
      return <MovedOffer />;
    case "rotation_in_progress":
    case "rotation_unfinished":
      return <CancelRotation />;
    default:
      return null;
  }
}

/**
 * Signed out of an account, the ways out besides signing in again (the account was deleted elsewhere, its new key is
 * lost, or this shared device was revoked): use Prio on this device only (the account is forgotten, every task stays),
 * or remove this device's tasks and key (after a confirmation that offers Export first, and warns when the device
 * holds an unfinished key replacement's new key).
 */
function LeaveAccount({ pendingKey }: { pendingKey: boolean }) {
  const { ready, busy, error, run } = useOp();
  const [confirming, setConfirming] = useState(false);
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
        <Button variant="outlined" disabled={!ready || busy} onClick={() => void run({ op: "setLocalOnly" })}>
          Use on this device only
        </Button>
        <Button color="error" disabled={!ready || busy} onClick={() => setConfirming(true)}>
          Remove this device's data
        </Button>
      </Box>
      <Typography variant="body2" color="text.secondary">
        Use on this device only: this device forgets the account and keeps every task, stored only here.
      </Typography>
      {error && <Alert severity="error">{error}</Alert>}
      <ConfirmDialog
        open={confirming}
        title="Remove this device's tasks and key?"
        message={removeDataMessage(pendingKey)}
        confirmLabel="Remove data"
        destructive
        busy={busy}
        onConfirm={() => {
          void run({ op: "signOut", removeData: true }).then(() => setConfirming(false));
        }}
        onClose={() => setConfirming(false)}
      >
        <Box sx={{ mt: 2 }}>
          <ExportButton />
        </Box>
      </ConfirmDialog>
    </Box>
  );
}

/**
 * Settings → Sync on a device with an account: the status and Sync now; who is signed in and "Account and devices"
 * (or, signed out, Sign in to the same account, use Prio on this device only, or remove this device's data); and what
 * to do about a status that needs it. A 0.3.x device (a `prio1:` key, no account yet) is signed out: it can sign in to
 * any account (the worker uses the key for its own), create one when the server takes signups, or use Prio on this
 * device only (the key goes, every task stays).
 */
export function SyncedPanel() {
  const engine = useEngine();
  const state = useSyncState();
  const now = useNow();
  const [account, setAccount] = useState<AccountState>(null);
  const [loaded, setLoaded] = useState(false);
  const [signingIn, setSigningIn] = useState<"signin" | "create" | null>(null);
  const [accountOpen, setAccountOpen] = useState(false);
  // What this site's server offers, for a 0.3.x device's Create account; "failed": it couldn't be reached.
  const [info, setInfo] = useState<ServerInfo | "failed" | null>(null);
  const legacy = loaded && account === null;
  const done = () => setSigningIn(null);

  useEffect(() => {
    if (!engine || !legacy) return;
    let stale = false;
    engine.call<ServerInfo>({ op: "serverInfo", server: ownSyncUrl(location.origin) }).then(
      (i) => {
        if (!stale) setInfo(i);
      },
      () => {
        if (!stale) setInfo("failed");
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, legacy]);

  // Every change of session comes with a sync state.
  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<AccountState>({ op: "account" }).then(
      (a) => {
        if (stale) return;
        setAccount(a);
        setLoaded(true);
      },
      (e: unknown) => console.error("account failed", e),
    );
    return () => {
      stale = true;
    };
  }, [engine, state]);

  // The offer stays up while a background sync runs (each one fails the same way until the person chooses): taking it
  // down would drop an open confirmation.
  const [settled, setSettled] = useState(state);
  if (state.status !== "syncing" && state !== settled) setSettled(state);

  return (
    <>
      <Box sx={{ display: "flex", alignItems: "center", gap: 2 }}>
        <Typography sx={{ flex: 1 }} color={syncNeedsAction(state) ? "error" : "text.primary"}>
          {syncText(state, now)}
        </Typography>
        <Button variant="outlined" disabled={!engine || state.status === "syncing"} onClick={() => void engine?.call({ op: "sync" }).catch((e: unknown) => console.error("sync failed", e))}>
          Sync now
        </Button>
      </Box>
      <Offer state={settled} account={account} />
      {account !== null && account.signedIn && signingIn === null && (
        <Box sx={{ display: "flex", alignItems: "center", gap: 2 }}>
          <Typography sx={{ flex: 1, overflowWrap: "anywhere" }}>
            Signed in as {account.email} on {hostOf(account.server)}
          </Typography>
          <Button variant="outlined" onClick={() => setAccountOpen(true)}>
            Account and devices
          </Button>
        </Box>
      )}
      {loaded && (account === null || !account.signedIn) && signingIn === null && (
        <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
          <Button variant="contained" disabled={!engine} onClick={() => setSigningIn("signin")}>
            Sign in
          </Button>
          {legacy && info !== null && info !== "failed" && info.signup !== "closed" && (
            <Button variant="outlined" disabled={!engine} onClick={() => setSigningIn("create")}>
              Create account
            </Button>
          )}
          {legacy && (
            <Button variant="outlined" disabled={!engine} onClick={() => void engine?.call({ op: "setLocalOnly" }).catch((e: unknown) => console.error("local only failed", e))}>
              Use on this device only
            </Button>
          )}
        </Box>
      )}
      {loaded && account !== null && !account.signedIn && signingIn === null && <LeaveAccount pendingKey={account.pendingKey} />}
      {account !== null && signingIn !== null && <SignInFlow start="signin" server={account.server} email={account.email} fixedServer onDone={done} onBack={done} />}
      {account === null && signingIn !== null && <SignInFlow start={signingIn} onDone={done} onBack={done} />}
      <AccountDialog open={accountOpen} onClose={() => setAccountOpen(false)} />
    </>
  );
}

type Step = "off" | "choose" | SignInStart;

/**
 * Settings while this device is local only: "Turn on sync", then create an account (when the server takes signups),
 * sign in or use a code, as on the Welcome screen. `onSigningIn` says whether a sign-in flow is open: the caller keeps
 * this panel up while it is, even once the device has an account (a signup waiting for its address to be confirmed
 * stores the account before its last step).
 */
export function SyncPanel({ onSigningIn }: { onSigningIn?(open: boolean): void }) {
  const engine = useEngine();
  const [step, setStep] = useState<Step>("off");
  // What this site's server offers (whether it takes signups); "failed": it couldn't be reached. The choices show once
  // it has answered, so Create account doesn't appear late or wrongly.
  const [info, setInfo] = useState<ServerInfo | "failed" | null>(null);
  const back = () => setStep("choose");
  const done = () => setStep("off");

  useEffect(() => {
    if (!engine || step !== "choose") return;
    let stale = false;
    engine.call<ServerInfo>({ op: "serverInfo", server: ownSyncUrl(location.origin) }).then(
      (i) => {
        if (!stale) setInfo(i);
      },
      () => {
        if (!stale) setInfo("failed");
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, step]);

  const flow = step === "create" || step === "signin" || step === "code";
  useEffect(() => {
    onSigningIn?.(flow);
  }, [flow, onSigningIn]);
  useEffect(() => () => onSigningIn?.(false), [onSigningIn]);

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Typography color="text.secondary">Sync is off on this device. Your tasks are stored only here.</Typography>
      {step === "off" && (
        <Box>
          <Button variant="outlined" disabled={!engine} onClick={() => setStep("choose")}>
            Turn on sync
          </Button>
        </Box>
      )}
      {step === "choose" && info === null && <CircularProgress size={24} aria-label="Asking the server" />}
      {step === "choose" && info !== null && (
        <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
          {info !== "failed" && info.signup !== "closed" && (
            <Button variant="contained" onClick={() => setStep("create")}>
              Create account
            </Button>
          )}
          <Button variant="outlined" onClick={() => setStep("signin")}>
            Sign in
          </Button>
          <Button variant="outlined" onClick={() => setStep("code")}>
            Set up with a code
          </Button>
          <Button onClick={() => setStep("off")}>Cancel</Button>
        </Box>
      )}
      {flow && <SignInFlow start={step} onDone={done} onBack={back} />}
    </Box>
  );
}
