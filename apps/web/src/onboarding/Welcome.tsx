import { useState } from "react";
import { Alert, Box, Button, Checkbox, FormControlLabel, FormHelperText, Paper, TextField, Typography } from "@mui/material";
import { foreignKeyWarning, keyServerUrl } from "../lib/keyUrl";
import { KeyDisplay } from "../settings/KeyPanel";
import { useEngine } from "../state/EngineProvider";

/** "invalid sync key: prefix" becomes "That isn't a valid Prio sync key (prefix)."; other failures keep their message. */
function invalidKeyMessage(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  const reason = /^(?:invalid input: )?invalid sync key: (.*)$/s.exec(m)?.[1];
  return reason === undefined ? m : `That isn't a valid Prio sync key (${reason}).`;
}

type Mode = "choose" | "create" | "join";

/** Shown instead of the board while no sync key is stored (design 7.5). */
export function Welcome({ onPaired }: { onPaired(): void }) {
  const engine = useEngine();
  const [mode, setMode] = useState<Mode>("choose");
  const [generated, setGenerated] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [pasted, setPasted] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const store = async (key: string) => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "setKey", key });
      onPaired();
    } catch (e) {
      setError(invalidKeyMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const create = async () => {
    if (!engine) return;
    try {
      setGenerated(await engine.call<string>({ op: "generateKey" }));
      setSaved(false);
      setError(null);
      setMode("create");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const foreign = foreignKeyWarning(keyServerUrl(pasted), location.origin);

  const back = () => {
    setMode("choose");
    setGenerated(null);
    setError(null);
  };

  return (
    <Box sx={{ minHeight: "100vh", display: "flex", alignItems: "center", justifyContent: "center", p: 2 }}>
      <Paper variant="outlined" sx={{ width: 480, maxWidth: "100%", p: 3, display: "flex", flexDirection: "column", gap: 2 }}>
        <Typography component="h1" variant="h5">
          Welcome to Prio
        </Typography>
        {mode === "choose" && (
          <>
            <Typography color="text.secondary">Your tasks are encrypted with a sync key that only you hold. Start a new one, or join with a key from another device.</Typography>
            {error && <Alert severity="error">{error}</Alert>}
            <Button variant="contained" onClick={() => void create()} disabled={!engine}>
              Create new key
            </Button>
            <Button variant="outlined" onClick={() => setMode("join")}>
              Join with existing key
            </Button>
          </>
        )}
        {mode === "create" && generated !== null && (
          <>
            <KeyDisplay value={generated} />
            <FormControlLabel control={<Checkbox checked={saved} onChange={(e) => setSaved(e.target.checked)} />} label="I've saved it" />
            {error && <Alert severity="error">{error}</Alert>}
            <Box sx={{ display: "flex", gap: 1, justifyContent: "flex-end" }}>
              <Button onClick={back}>Back</Button>
              <Button variant="contained" disabled={!saved || busy} onClick={() => void store(generated)}>
                Continue
              </Button>
            </Box>
          </>
        )}
        {mode === "join" && (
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
                spellCheck={false}
                slotProps={{ input: { sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
              />
              {foreign && (
                <Alert severity="warning" sx={{ mt: 1 }}>
                  {foreign}
                </Alert>
              )}
              {error && (
                <FormHelperText error role="alert">
                  {error}
                </FormHelperText>
              )}
            </Box>
            <Box sx={{ display: "flex", gap: 1, justifyContent: "flex-end" }}>
              <Button onClick={back}>Back</Button>
              <Button variant="contained" disabled={busy} onClick={() => void store(pasted)}>
                Join
              </Button>
            </Box>
          </>
        )}
      </Paper>
    </Box>
  );
}
