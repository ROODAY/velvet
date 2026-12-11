import { useState } from "react";
import { Alert, Box, Button, TextField, Typography } from "@mui/material";
import type { ServerProbe } from "../engine/rpc";
import { foreignKeyWarning } from "../lib/joinLink";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { CHOICES, SignInFlow, type SignInStart } from "../account/SignInFlow";
import { useEngine } from "../state/EngineProvider";

/**
 * "invalid sync key: prefix" becomes "That isn't a valid Prio sync key (prefix).", and "invalid server URL: no host"
 * becomes "That isn't a valid server address (no host)."; other failures keep their message.
 */
function invalidKeyMessage(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  const reason = /^(?:invalid input: )?invalid sync key: (.*)$/s.exec(m)?.[1];
  if (reason !== undefined) return `That isn't a valid Prio sync key (${reason}).`;
  const bad = /^(?:invalid input: )?invalid server URL: (.*)$/s.exec(m)?.[1];
  return bad === undefined ? m : `That isn't a valid server address (${bad}).`;
}

export const PROBE_TEXT: Record<ServerProbe, string> = {
  has_data: "This server has your account's data.",
  no_data: "No Prio data for your account at this address.",
  refused: "This server refuses your account.",
  not_a_sync_server: "That address isn't a Prio sync server.",
  unreachable: "Couldn't reach that address.",
};

const PROBE_SEVERITY: Record<ServerProbe, "success" | "info" | "error"> = { has_data: "success", no_data: "info", refused: "error", not_a_sync_server: "error", unreachable: "error" };

/**
 * Settings → Sync → "Server: <url>" with Change: an address, Check (what the server says about this account), then Save.
 * Only an address that has the account's data can be saved. One with none is offered the upload instead: every device
 * that shows this row has synced, so a plain sync there would stop at "This server doesn't have your account".
 * Nothing is saved until Save or the upload succeeds.
 */
export function ServerSetting({ server, onChanged }: { server: string; onChanged(): void }) {
  const engine = useEngine();
  const [editing, setEditing] = useState(false);
  const [input, setInput] = useState("");
  const [probe, setProbe] = useState<ServerProbe | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const foreign = editing ? foreignKeyWarning(input, location.origin) : null;

  const edit = () => {
    setInput(server);
    setProbe(null);
    setError(null);
    setEditing(true);
  };
  const type = (v: string) => {
    setInput(v);
    setProbe(null); // a Check answers for the address it checked only
    setError(null);
  };

  const check = async () => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      setProbe(await engine.call<ServerProbe>({ op: "probeServer", server: input }));
    } catch (e) {
      setProbe(null);
      setError(invalidKeyMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const apply = async (op: "setServer" | "uploadToServer") => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op, server: input });
      setEditing(false);
      onChanged();
    } catch (e) {
      // The core refuses an upload unless the server still has no data: say what the server says now.
      let now: ServerProbe | null = null;
      try {
        now = await engine.call<ServerProbe>({ op: "probeServer", server: input });
      } catch {
        // keep the error below
      }
      setProbe(now);
      if (now === null || now === probe) setError(invalidKeyMessage(e));
    } finally {
      setBusy(false);
    }
  };

  if (!editing) {
    return (
      <Box sx={{ display: "flex", alignItems: "center", gap: 2 }}>
        <Typography sx={{ flex: 1, overflowWrap: "anywhere" }}>Server: {server}</Typography>
        <Button variant="outlined" disabled={!engine} onClick={edit}>
          Change
        </Button>
      </Box>
    );
  }
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      <TextField label="Server address" value={input} onChange={(e) => type(e.target.value)} fullWidth size="small" autoFocus disabled={busy} spellCheck={false} />
      {foreign && <Alert severity="warning">{foreign}</Alert>}
      {probe && <Alert severity={PROBE_SEVERITY[probe]}>{PROBE_TEXT[probe]}</Alert>}
      {error && <Alert severity="error">{error}</Alert>}
      <Box sx={{ display: "flex", gap: 1, justifyContent: "flex-end", flexWrap: "wrap" }}>
        <Button onClick={() => setEditing(false)} disabled={busy}>
          Cancel
        </Button>
        <Button variant="outlined" onClick={() => void check()} disabled={busy || input.trim() === ""}>
          Check
        </Button>
        {probe === "no_data" ? (
          <Button variant="contained" onClick={() => void apply("uploadToServer")} disabled={busy}>
            Upload this device's tasks to this server
          </Button>
        ) : (
          <Button variant="contained" onClick={() => void apply("setServer")} disabled={busy || probe !== "has_data"}>
            Save
          </Button>
        )}
      </Box>
    </Box>
  );
}

const help = (mode: "KeepRemote" | "Merge") => CHOICES.find((c) => c.mode === mode)!.help;

/**
 * After "This server's tasks don't match this device's": rejoin keeping the server's tasks, or merge both. Keeping the
 * server's tasks removes this device's, including changes that never synced anywhere, so it needs a confirmation.
 *
 * With `pendingUpload` (an upload to that server hasn't finished, so this device can't sync anywhere else): retry the
 * upload, or keep the server's tasks. Merge would sync the replica the upload rebuilt, so it isn't offered.
 */
export function MismatchOffer({ pendingUpload = null }: { pendingUpload?: string | null }) {
  const engine = useEngine();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const resolve = async (mode: "KeepRemote" | "Merge" | "RetryUpload") => {
    if (!engine) return;
    setConfirming(false);
    setBusy(true);
    setError(null);
    try {
      if (mode === "RetryUpload") {
        if (pendingUpload !== null) await engine.call({ op: "uploadToServer", server: pendingUpload });
      } else await engine.call({ op: "resolveMismatch", mode });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
        <Button variant="outlined" disabled={!engine || busy} onClick={() => setConfirming(true)}>
          Use the server's tasks
        </Button>
        {pendingUpload === null ? (
          <Button variant="outlined" disabled={!engine || busy} onClick={() => void resolve("Merge")}>
            Merge
          </Button>
        ) : (
          <Button variant="outlined" disabled={!engine || busy} onClick={() => void resolve("RetryUpload")}>
            Retry the upload
          </Button>
        )}
      </Box>
      <Typography variant="body2" color="text.secondary">
        {pendingUpload === null ? (
          <>
            Use the server's tasks: {help("KeepRemote")} Merge: {help("Merge")}
          </>
        ) : (
          <>Use the server's tasks: {help("KeepRemote")}</>
        )}
      </Typography>
      {error && <Alert severity="error">{error}</Alert>}
      <ConfirmDialog
        open={confirming}
        title="Replace the tasks on this device?"
        message="This device's tasks will be removed and replaced with the server's. Changes made on this device that never synced will be lost."
        confirmLabel="Replace this device's tasks"
        destructive
        onConfirm={() => void resolve("KeepRemote")}
        onClose={() => setConfirming(false)}
      />
    </Box>
  );
}

type Step = "off" | "choose" | SignInStart;

/** Settings while this device is local only: "Turn on sync", then create an account, sign in or use a code, as on the Welcome screen. */
export function SyncPanel() {
  const engine = useEngine();
  const [step, setStep] = useState<Step>("off");
  const back = () => setStep("choose");
  // Once signed in the worker reports a sync state, the device mode becomes synced and Settings shows the synced panel.
  const done = () => setStep("off");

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
      {step === "choose" && (
        <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
          <Button variant="contained" onClick={() => setStep("create")}>
            Create account
          </Button>
          <Button variant="outlined" onClick={() => setStep("signin")}>
            Sign in
          </Button>
          <Button variant="outlined" onClick={() => setStep("code")}>
            Set up with a code
          </Button>
          <Button onClick={() => setStep("off")}>Cancel</Button>
        </Box>
      )}
      {(step === "create" || step === "signin" || step === "code") && <SignInFlow start={step} onDone={done} onBack={back} />}
    </Box>
  );
}
