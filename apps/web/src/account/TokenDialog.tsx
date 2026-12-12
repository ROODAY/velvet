import { useState } from "react";
import {
  Alert,
  Box,
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  FormControlLabel,
  FormLabel,
  Radio,
  RadioGroup,
  TextField,
  Typography,
} from "@mui/material";
import { useNow } from "../app/SyncStatus";
import { localTz } from "../lib/dateLabels";
import { useEngine } from "../state/EngineProvider";
import { CopyButton } from "./CopyButton";
import { type ExpiryChoice, SCOPES, agentEnv, tokenExpiry, tokenName, ymd } from "./devices";
import { passwordErrorText } from "./PasswordPrompt";

type Created = { token: string; id: number; server: string; clientId: string; keyFormat: 1 | 2 };

/**
 * Create token: a name, scopes (`sync` always), an expiry; then the token, shown once, with the settings an agent needs
 * besides the key. The form is mounted while the dialog is open, so the token leaves state when it closes.
 * `onCreated` runs once a token exists (for the device list to refresh).
 */
export function TokenDialog({ open, onClose, onCreated }: { open: boolean; onClose(): void; onCreated(): void }) {
  // While Create runs, Escape and the backdrop don't close it (the token would be made but never shown).
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onClose={busy ? undefined : onClose} maxWidth="sm" fullWidth aria-labelledby="token-title">
      <TokenForm onClose={onClose} onCreated={onCreated} busy={busy} setBusy={setBusy} />
    </Dialog>
  );
}

function TokenForm({ onClose, onCreated, busy, setBusy }: { onClose(): void; onCreated(): void; busy: boolean; setBusy(b: boolean): void }) {
  const engine = useEngine();
  const now = useNow();
  const [name, setName] = useState("");
  const [scopes, setScopes] = useState<Set<string>>(new Set(["sync"]));
  const [choice, setChoice] = useState<ExpiryChoice>("never");
  const [date, setDate] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<Created | null>(null);

  const validName = tokenName(name);
  const expiry = tokenExpiry(choice, date, localTz());

  const toggle = (scope: string, on: boolean) =>
    setScopes((s) => {
      const n = new Set(s);
      if (on) n.add(scope);
      else n.delete(scope);
      return n;
    });

  const submit = async () => {
    if (!engine || validName === null || expiry === null) return;
    setBusy(true);
    setError(null);
    try {
      const r = await engine.call<Created>({ op: "createToken", name: validName, scopes: SCOPES.map((s) => s.scope).filter((s) => scopes.has(s)), expiry });
      setCreated(r);
      onCreated();
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  if (created !== null) {
    return (
      <>
        <DialogTitle id="token-title">Create token</DialogTitle>
        <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
          <Typography>Token {validName ?? ""} created. Give it to the agent with these settings.</Typography>
          <Box sx={{ display: "flex", gap: 1, alignItems: "flex-start" }}>
            <TextField
              label="Token"
              value={created.token}
              fullWidth
              size="small"
              slotProps={{ htmlInput: { readOnly: true, spellCheck: false }, input: { sx: { fontFamily: "monospace", fontSize: 12 } } }}
              onFocus={(e) => e.target.select()}
            />
            <CopyButton text={created.token} />
          </Box>
          <Box sx={{ display: "flex", gap: 1, alignItems: "flex-start" }}>
            <TextField
              label="Agent settings"
              value={agentEnv(created)}
              multiline
              fullWidth
              size="small"
              slotProps={{ htmlInput: { readOnly: true, spellCheck: false }, input: { sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
              onFocus={(e) => e.target.select()}
            />
            <CopyButton text={agentEnv(created)} />
          </Box>
          <Typography>The agent also needs your encryption key as PRIO_KEY.</Typography>
          <Alert severity="warning">This token can't be shown again after you close this.</Alert>
        </DialogContent>
        <DialogActions>
          <Button variant="contained" onClick={onClose}>
            Done
          </Button>
        </DialogActions>
      </>
    );
  }

  return (
    <>
      <DialogTitle id="token-title">Create token</DialogTitle>
      <Box
        component="form"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 2 }}>
          <Typography variant="body2" color="text.secondary">
            A token lets an agent or a script sync this account's tasks. It can do only what its scopes allow, and never change the password, replace the key or delete the account.
          </Typography>
          <TextField
            label="Name"
            value={name}
            onChange={(e) => setName(e.target.value)}
            fullWidth
            size="small"
            autoFocus
            disabled={busy}
            error={name !== "" && validName === null}
            helperText={name !== "" && validName === null ? "1 to 100 characters." : "Such as the agent and where it runs."}
          />
          <Box component="fieldset" sx={{ border: 0, p: 0, m: 0, display: "flex", flexDirection: "column", gap: 0.5 }}>
            <FormLabel component="legend" sx={{ mb: 0.5 }}>
              Scopes
            </FormLabel>
            {SCOPES.map(({ scope, line }) => (
              <FormControlLabel
                key={scope}
                sx={{ alignItems: "flex-start" }}
                control={
                  <Checkbox
                    checked={scopes.has(scope)}
                    disabled={scope === "sync" || busy}
                    onChange={(e) => toggle(scope, e.target.checked)}
                    slotProps={{ input: { "aria-label": scope, "aria-describedby": `scope-${scope}` } }}
                    sx={{ pt: 0.25 }}
                  />
                }
                label={
                  <Box>
                    <Typography sx={{ fontFamily: "monospace" }}>{scope}</Typography>
                    <Typography id={`scope-${scope}`} variant="body2" color="text.secondary">
                      {line}
                    </Typography>
                  </Box>
                }
              />
            ))}
          </Box>
          <Box component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
            <FormLabel component="legend" id="token-expiry">
              Expiry
            </FormLabel>
            <RadioGroup row aria-labelledby="token-expiry" value={choice} onChange={(e) => setChoice(e.target.value as ExpiryChoice)}>
              <FormControlLabel value="never" control={<Radio />} label="No expiry" disabled={busy} />
              <FormControlLabel value="30" control={<Radio />} label="30 days" disabled={busy} />
              <FormControlLabel value="90" control={<Radio />} label="90 days" disabled={busy} />
              <FormControlLabel value="date" control={<Radio />} label="A date" disabled={busy} />
            </RadioGroup>
            {choice === "date" && (
              <TextField
                label="Expiry date"
                type="date"
                value={date}
                onChange={(e) => setDate(e.target.value)}
                size="small"
                disabled={busy}
                helperText="It works through this day."
                slotProps={{ inputLabel: { shrink: true }, htmlInput: { min: ymd(now) } }}
                sx={{ mt: 1 }}
              />
            )}
          </Box>
          {error && <Alert severity="error">{error}</Alert>}
        </DialogContent>
        <DialogActions>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button type="submit" variant="contained" disabled={!engine || busy || validName === null || expiry === null}>
            Create
          </Button>
        </DialogActions>
      </Box>
    </>
  );
}
