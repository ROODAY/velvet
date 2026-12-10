import { useEffect, useState } from "react";
import {
  Alert,
  Box,
  Button,
  Checkbox,
  CircularProgress,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  FormControl,
  FormControlLabel,
  FormHelperText,
  Radio,
  RadioGroup,
  TextField,
  Typography,
} from "@mui/material";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import type { JoinCheck, JoinMode } from "../engine/rpc";
import { foreignKeyWarning, ownSyncUrl, parseJoinInput } from "../lib/joinLink";
import { KeyDisplay } from "../settings/KeyPanel";
import { useEngine } from "../state/EngineProvider";

/**
 * "invalid sync key: prefix" becomes "That isn't a valid Prio sync key (prefix).", and "invalid server URL: no host"
 * becomes "That isn't a valid server address (no host)."; other failures keep their message.
 */
export function invalidKeyMessage(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  const reason = /^(?:invalid input: )?invalid sync key: (.*)$/s.exec(m)?.[1];
  if (reason !== undefined) return `That isn't a valid Prio sync key (${reason}).`;
  const bad = /^(?:invalid input: )?invalid server URL: (.*)$/s.exec(m)?.[1];
  return bad === undefined ? m : `That isn't a valid server address (${bad}).`;
}

/** A field that still holds nothing or the default, which a pasted key's server may fill (surrounding whitespace and a trailing `/` ignored). */
const isDefaultServer = (field: string, fallback: string): boolean => {
  const s = field.trim().replace(/\/+$/, "");
  return s === "" || s === fallback;
};

/** Shows a new key, and joins it once the person has saved it. A new key's server is empty, so no question is asked. */
export function CreateKey({ onDone, onBack }: { onDone(): void; onBack(): void }) {
  const engine = useEngine();
  const [generated, setGenerated] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<string>({ op: "generateKey" }).then(
      (k) => {
        if (!stale) setGenerated(k);
      },
      (e: unknown) => {
        if (!stale) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      stale = true;
    };
  }, [engine]);

  const submit = async () => {
    if (!engine || generated === null) return;
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "join", key: generated, server: ownSyncUrl(location.origin), mode: null });
      onDone();
    } catch (e) {
      setError(invalidKeyMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {generated !== null && <KeyDisplay value={generated} />}
      <FormControlLabel control={<Checkbox checked={saved} onChange={(e) => setSaved(e.target.checked)} />} label="I've saved it" />
      {error && <Alert severity="error">{error}</Alert>}
      <Box sx={{ display: "flex", gap: 1, justifyContent: "flex-end" }}>
        <Button onClick={onBack} disabled={busy}>
          Back
        </Button>
        <Button variant="contained" disabled={!saved || busy || generated === null} onClick={() => void submit()}>
          Continue
        </Button>
      </Box>
    </>
  );
}

export const CHOICES: { mode: JoinMode; label: string; help: string }[] = [
  { mode: "Merge", label: "Merge", help: "Keep both. Lists with the same name are combined." },
  { mode: "KeepLocal", label: "Keep this device's tasks", help: "Replace the tasks on the server with this device's. Your other devices will lose their tasks the next time they sync." },
  { mode: "KeepRemote", label: "Keep the server's tasks", help: "Remove this device's tasks and use the ones from the server." },
];

/**
 * Paste a key or a `prio://join` link, check it, ask what to do with this device's tasks when both sides have data, then join.
 * The key is stored by the worker only after the join succeeds.
 */
export function JoinFlow({ onDone, onBack }: { onDone(): void; onBack(): void }) {
  const engine = useEngine();
  const fallback = ownSyncUrl(location.origin);
  const [pasted, setPasted] = useState("");
  const [server, setServer] = useState(fallback);
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  const [choice, setChoice] = useState<JoinMode>("Merge");
  const [confirmingKeepLocal, setConfirmingKeepLocal] = useState(false);

  const foreign = foreignKeyWarning(server, location.origin);
  // What goes to the worker: the key out of a link, else the text as pasted (the worker says what is wrong with it).
  const key = parseJoinInput(pasted)?.key ?? pasted;

  const paste = (text: string) => {
    setPasted(text);
    const found = parseJoinInput(text)?.server;
    if (found && isDefaultServer(server, fallback)) setServer(found);
  };

  const run = async (mode: JoinMode | null) => {
    if (!engine) return;
    setAsking(false);
    setConfirmingKeepLocal(false);
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "join", key, server, mode });
      onDone();
    } catch (e) {
      setError(invalidKeyMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const start = async () => {
    if (!engine) return;
    setChecking(true);
    setError(null);
    try {
      const check = await engine.call<JoinCheck>({ op: "checkJoin", key, server });
      if (check.ask) {
        setAsking(true); // the last choice stays selected, so a retry after a failure offers the same one
      } else {
        setChecking(false);
        await run(null);
      }
    } catch (e) {
      setError(invalidKeyMessage(e));
    } finally {
      setChecking(false);
    }
  };

  const choose = () => {
    if (choice === "KeepLocal") setConfirmingKeepLocal(true);
    else void run(choice);
  };

  return (
    <>
      <Typography color="text.secondary">Paste the sync key or join link from your other device or the Prio command line.</Typography>
      <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
        <TextField
          label="Sync key"
          value={pasted}
          onChange={(e) => paste(e.target.value)}
          multiline
          fullWidth
          size="small"
          error={error !== null}
          autoFocus
          disabled={checking || busy}
          spellCheck={false}
          slotProps={{ input: { sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
        />
        <TextField label="Server" value={server} onChange={(e) => setServer(e.target.value)} fullWidth size="small" disabled={checking || busy} spellCheck={false} />
        {foreign && <Alert severity="warning">{foreign}</Alert>}
        {checking && (
          <FormHelperText role="status" sx={{ mx: 0 }}>
            Checking your key…
          </FormHelperText>
        )}
        {busy && (
          <FormHelperText role="status" sx={{ mx: 0, display: "flex", alignItems: "center", gap: 1 }}>
            <CircularProgress size={14} aria-hidden="true" />
            Downloading your tasks… This can take a few seconds for a large account.
          </FormHelperText>
        )}
        {error && (
          <FormHelperText error role="alert">
            {error}
          </FormHelperText>
        )}
      </Box>
      <Box sx={{ display: "flex", gap: 1, justifyContent: "flex-end" }}>
        <Button onClick={onBack} disabled={busy}>
          Back
        </Button>
        <Button variant="contained" disabled={!engine || checking || busy} onClick={() => void start()}>
          Join
        </Button>
      </Box>

      <Dialog open={asking} onClose={() => setAsking(false)} maxWidth="xs" fullWidth aria-labelledby="join-question-title">
        <DialogTitle id="join-question-title">This key already has tasks. What should happen to the tasks on this device?</DialogTitle>
        <DialogContent>
          <FormControl>
            <RadioGroup value={choice} onChange={(e) => setChoice(e.target.value as JoinMode)}>
              {CHOICES.map((c) => (
                <FormControlLabel
                  key={c.mode}
                  value={c.mode}
                  sx={{ alignItems: "flex-start", mb: 1 }}
                  control={<Radio autoFocus={c.mode === choice} sx={{ pt: 0.5 }} />}
                  label={
                    <Box>
                      <Typography>{c.label}</Typography>
                      <Typography variant="body2" color="text.secondary">
                        {c.help}
                      </Typography>
                    </Box>
                  }
                />
              ))}
            </RadioGroup>
          </FormControl>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setAsking(false)}>Cancel</Button>
          <Button variant="contained" onClick={choose}>
            Continue
          </Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={confirmingKeepLocal}
        title="Replace the tasks on the server?"
        message="The tasks on the server will be removed and replaced with this device's. Your other devices will lose their tasks the next time they sync."
        confirmLabel="Replace server tasks"
        destructive
        onConfirm={() => void run("KeepLocal")}
        onClose={() => setConfirmingKeepLocal(false)}
      />
    </>
  );
}
