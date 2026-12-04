import { useEffect, useState } from "react";
import {
  Alert,
  Box,
  Button,
  Checkbox,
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
import { foreignKeyWarning, keyServerUrl } from "../lib/keyUrl";
import { KeyDisplay } from "../settings/KeyPanel";
import { useEngine } from "../state/EngineProvider";

/** "invalid sync key: prefix" becomes "That isn't a valid Prio sync key (prefix)."; other failures keep their message. */
function invalidKeyMessage(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  const reason = /^(?:invalid input: )?invalid sync key: (.*)$/s.exec(m)?.[1];
  return reason === undefined ? m : `That isn't a valid Prio sync key (${reason}).`;
}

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
      await engine.call({ op: "join", key: generated, mode: null });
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

const CHOICES: { mode: JoinMode; label: string; help: string }[] = [
  { mode: "Merge", label: "Merge", help: "Keep both. Lists with the same name are combined." },
  { mode: "KeepLocal", label: "Keep this device's tasks", help: "Replace the tasks on the server with this device's. Your other devices will lose their tasks the next time they sync." },
  { mode: "KeepRemote", label: "Keep the server's tasks", help: "Remove this device's tasks and use the ones from the server." },
];

/**
 * Paste a key, check it, ask what to do with this device's tasks when both sides have data, then join.
 * The key is stored by the worker only after the join succeeds.
 */
export function JoinFlow({ onDone, onBack }: { onDone(): void; onBack(): void }) {
  const engine = useEngine();
  const [pasted, setPasted] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  const [choice, setChoice] = useState<JoinMode>("Merge");
  const [confirmingKeepLocal, setConfirmingKeepLocal] = useState(false);

  const foreign = foreignKeyWarning(keyServerUrl(pasted), location.origin);

  const run = async (mode: JoinMode | null) => {
    if (!engine) return;
    setAsking(false);
    setConfirmingKeepLocal(false);
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "join", key: pasted, mode });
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
      const check = await engine.call<JoinCheck>({ op: "checkJoin", key: pasted });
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
      <Typography color="text.secondary">Paste the sync key from your other device or the Prio command line.</Typography>
      <Box>
        <TextField
          label="Sync key"
          value={pasted}
          onChange={(e) => setPasted(e.target.value)}
          multiline
          fullWidth
          size="small"
          error={error !== null}
          autoFocus
          disabled={checking || busy}
          spellCheck={false}
          slotProps={{ input: { sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
        />
        {foreign && (
          <Alert severity="warning" sx={{ mt: 1 }}>
            {foreign}
          </Alert>
        )}
        {checking && (
          <FormHelperText role="status" sx={{ mx: 0 }}>
            Checking your key…
          </FormHelperText>
        )}
        {busy && (
          <FormHelperText role="status" sx={{ mx: 0 }}>
            Joining…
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
