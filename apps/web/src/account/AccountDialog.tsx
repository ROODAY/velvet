import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Alert, Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, Typography } from "@mui/material";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { type AccountState, EngineError, type Me, type ServerInfo } from "../engine/rpc";
import { ExportButton } from "../settings/ImportExport";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { ChangePassword, TASKWARRIOR_SIGNED_OUT_BY_PASSWORD, passwordChangedText } from "./ChangePassword";
import { DevicesPanel } from "./DevicesPanel";
import { KeyPanel } from "./KeyPanel";
import { PairPanel } from "./PairPanel";
import { PasswordPrompt, passwordErrorText } from "./PasswordPrompt";
import { TaskwarriorPanel } from "./TaskwarriorPanel";
import { TokenDialog } from "./TokenDialog";

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Box component="section" aria-label={title} sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Typography component="h3" variant="subtitle2" color="text.secondary">
        {title}
      </Typography>
      {children}
    </Box>
  );
}

/** A button that sends the confirmation email again, then says where it went. */
export function ResendEmail({ email, label = "Resend the email" }: { email: string; label?: string }) {
  const engine = useEngine();
  const [state, setState] = useState<"idle" | "sending" | "sent">("idle");
  const [error, setError] = useState<string | null>(null);
  const resend = async () => {
    if (!engine) return;
    setState("sending");
    setError(null);
    try {
      await engine.call({ op: "verifyResend" });
      setState("sent");
    } catch (e) {
      setState("idle");
      setError(passwordErrorText(e));
    }
  };
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1, alignItems: "flex-start" }}>
      {state === "sent" ? (
        <Typography role="status">We sent a new link to {email}.</Typography>
      ) : (
        <Button variant="outlined" size="small" disabled={!engine || state === "sending"} onClick={() => void resend()}>
          {label}
        </Button>
      )}
      {error && <Alert severity="error">{error}</Alert>}
    </Box>
  );
}

type Confirm = "signOut" | "remove" | "delete" | "password" | "token" | null;

/** The confirmation of removing this device's data; `pendingKey`: the device holds an unfinished replacement's key. */
export function removeDataMessage(pendingKey: boolean): string {
  const tasks = "Tasks that haven't synced are lost. Export them first if you need them.";
  return pendingKey ? `${tasks} This device also holds the new key of an unfinished key replacement: removing the data loses it.` : tasks;
}

/**
 * Settings → Account and devices. Account: the email (and whether it is confirmed), Change password, Sign out, Sign
 * out and remove this device's data, Delete account. Devices: the account's devices and tokens, Create token, and a
 * setup code for another device. Encryption key: show, replace, cancel a pending replacement. Taskwarrior: Set up
 * Taskwarrior.
 */
export function AccountDialog({ open, onClose }: { open: boolean; onClose(): void }) {
  // The content is mounted while the dialog is open: each opening reads the account afresh.
  return (
    <Dialog open={open} onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="account-title">
      <AccountContent onClose={onClose} />
    </Dialog>
  );
}

function AccountContent({ onClose }: { onClose(): void }) {
  const engine = useEngine();
  const syncState = useSyncState();
  const [account, setAccount] = useState<AccountState>(null);
  // `me`, or "unconfirmed" when the server refuses it until the address is confirmed.
  const [me, setMe] = useState<Me | "unconfirmed" | null>(null);
  const [info, setInfo] = useState<ServerInfo | null>(null);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Bumped after an action that changes the device list elsewhere (a token made, a setup code gone).
  const [devicesVersion, setDevicesVersion] = useState(0);
  const refreshDevices = useCallback(() => setDevicesVersion((n) => n + 1), []);
  // Bumped after a password change: it ends a shown setup code (remounting the panel drops it).
  const [pairKey, setPairKey] = useState(0);
  // A password change signed Taskwarrior out.
  const [taskwarriorOut, setTaskwarriorOut] = useState(false);

  // Bumped after a key replacement: the account's client id changed.
  const [accountVersion, setAccountVersion] = useState(0);
  const keyReplaced = useCallback(() => {
    setAccountVersion((n) => n + 1);
    setDevicesVersion((n) => n + 1);
  }, []);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    void (async () => {
      const a = await engine.call<AccountState>({ op: "account" });
      if (stale || a === null) return;
      setAccount(a);
      engine.call<ServerInfo>({ op: "serverInfo", server: a.server }).then(
        (i) => {
          if (!stale) setInfo(i);
        },
        () => {},
      );
      try {
        const m = await engine.call<Me>({ op: "me" });
        if (!stale) setMe(m);
      } catch (e) {
        if (!stale && e instanceof EngineError && e.kind === "email_unconfirmed") setMe("unconfirmed");
      }
    })().catch((e: unknown) => {
      if (!stale) setError(passwordErrorText(e));
    });
    return () => {
      stale = true;
    };
  }, [engine, accountVersion]);

  // Signed out while open (here or by the server): nothing here works any more.
  const signedOut = syncState.status === "signed_out" || syncState.status === "local";
  useEffect(() => {
    if (signedOut && confirm === null) onClose();
  }, [signedOut, confirm, onClose]);

  const email = me !== null && me !== "unconfirmed" ? me.email : (account?.email ?? "");
  const unconfirmed = me === "unconfirmed" || (me !== null && !me.email_verified && info?.email_confirmation === true);

  // The confirmation stays up, its buttons off, until the sign-out is done: a second confirm can't run it twice.
  const [signingOut, setSigningOut] = useState(false);
  const signOut = async (removeData: boolean) => {
    if (!engine || signingOut) return;
    setSigningOut(true);
    setError(null);
    try {
      await engine.call({ op: "signOut", removeData });
      setConfirm(null);
      onClose();
    } catch (e) {
      setConfirm(null);
      setError(passwordErrorText(e));
    } finally {
      setSigningOut(false);
    }
  };

  const deleteAccount = async (password: string) => {
    if (!engine) return;
    await engine.call({ op: "deleteAccount", password });
    setConfirm(null);
    onClose();
  };

  return (
    <>
      <DialogTitle id="account-title">Account and devices</DialogTitle>
      <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 3 }}>
        <Section title="Account">
          <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
            <Typography sx={{ overflowWrap: "anywhere" }}>
              {email}
              {unconfirmed && (
                <Typography component="span" color="text.secondary">
                  {" "}
                  (not confirmed)
                </Typography>
              )}
            </Typography>
            {unconfirmed && <ResendEmail email={email} label="Resend" />}
          </Box>
          {done && <Alert severity="success">{done}</Alert>}
          {error && <Alert severity="error">{error}</Alert>}
          <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
            <Button variant="outlined" disabled={!engine || account === null} onClick={() => setConfirm("password")}>
              Change password
            </Button>
            <Button variant="outlined" disabled={!engine} onClick={() => setConfirm("signOut")}>
              Sign out
            </Button>
          </Box>
          <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
            <Button color="error" disabled={!engine} onClick={() => setConfirm("remove")}>
              Sign out and remove this device's data
            </Button>
            <Button color="error" disabled={!engine} onClick={() => setConfirm("delete")}>
              Delete account
            </Button>
          </Box>
        </Section>
        <Section title="Devices">
          {unconfirmed && <Typography color="text.secondary">Confirm your email to add devices and tokens.</Typography>}
          <DevicesPanel version={devicesVersion} unconfirmed={unconfirmed} />
          <Box>
            <Button variant="outlined" disabled={!engine || account === null || unconfirmed} onClick={() => setConfirm("token")}>
              Create token
            </Button>
          </Box>
        </Section>
        <Section title="Set up another device">
          <PairPanel key={pairKey} onHidden={refreshDevices} disabled={unconfirmed} />
        </Section>
        <Section title="Encryption key">
          <KeyPanel ready={account !== null && me !== null} confirmed={!unconfirmed} onReplaced={keyReplaced} />
        </Section>
        <Section title="Taskwarrior">
          {/* A key replacement or a password change can sign the shown token out: remounting drops its settings. */}
          <TaskwarriorPanel
            key={`${accountVersion}-${pairKey}`}
            ready={account !== null && me !== null}
            confirmed={!unconfirmed}
            notice={taskwarriorOut ? TASKWARRIOR_SIGNED_OUT_BY_PASSWORD : null}
            onSetUp={() => {
              setTaskwarriorOut(false);
              refreshDevices();
            }}
          />
        </Section>
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>Close</Button>
      </DialogActions>
      <TokenDialog open={confirm === "token"} onClose={() => setConfirm(null)} onCreated={refreshDevices} />
      <ChangePassword
        open={confirm === "password"}
        email={email}
        onClose={() => setConfirm(null)}
        onChanged={(n, taskwarrior) => {
          setConfirm(null);
          setDone(passwordChangedText(n));
          setTaskwarriorOut(taskwarrior);
          refreshDevices();
          setPairKey((k) => k + 1);
        }}
      />
      <ConfirmDialog
        open={confirm === "signOut"}
        title="Sign out of this device?"
        message="Your tasks and key stay here, so signing back in needs only your password."
        confirmLabel="Sign out"
        busy={signingOut}
        onConfirm={() => void signOut(false)}
        onClose={() => setConfirm(null)}
      />
      <ConfirmDialog
        open={confirm === "remove"}
        title="Remove this device's tasks and key?"
        message={removeDataMessage(account?.pendingKey ?? false)}
        confirmLabel="Sign out and remove data"
        destructive
        busy={signingOut}
        onConfirm={() => void signOut(true)}
        onClose={() => setConfirm(null)}
      >
        <Box sx={{ mt: 2 }}>
          <ExportButton />
        </Box>
      </ConfirmDialog>
      <PasswordPrompt
        open={confirm === "delete"}
        title="Delete account?"
        message="The server's copy of every task is deleted. This device keeps its tasks, on this device only. Export them first if you want a copy."
        confirmLabel="Delete account"
        destructive
        onSubmit={deleteAccount}
        onClose={() => setConfirm(null)}
      >
        <Box>
          <ExportButton />
        </Box>
      </PasswordPrompt>
    </>
  );
}
