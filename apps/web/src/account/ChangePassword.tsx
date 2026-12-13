import { useEffect, useState } from "react";
import { Alert, Box, Button, Checkbox, Dialog, DialogActions, DialogContent, DialogTitle, FormControlLabel, TextField, Typography } from "@mui/material";
import { type SessionInfo, hasTaskwarrior } from "../engine/rpc";
import { useNow } from "../app/SyncStatus";
import { localTz, relativeTime } from "../lib/dateLabels";
import { useEngine } from "../state/EngineProvider";
import { passwordErrorText } from "./PasswordPrompt";
import { StrengthMeter, longEnough } from "./StrengthMeter";

/** "Password changed. N other devices and tokens were signed out." */
export function passwordChangedText(n: number): string {
  if (n === 0) return "Password changed.";
  if (n === 1) return "Password changed. 1 other device or token was signed out.";
  return `Password changed. ${n} other devices and tokens were signed out.`;
}

/** After a password change that signed a Taskwarrior token out (shown in the Taskwarrior section). */
export const TASKWARRIOR_SIGNED_OUT_BY_PASSWORD = "Taskwarrior was signed out. Set it up again here.";

/**
 * Change password: the current one, the new one with the strength meter, and the account's other sessions, each
 * ticked (a ticked one is signed out). `onChanged` gets how many were signed out, and whether a Taskwarrior token was
 * among them.
 */
export function ChangePassword({ open, email, onClose, onChanged }: { open: boolean; email: string; onClose(): void; onChanged(signedOut: number, taskwarrior: boolean): void }) {
  // The form is mounted while the dialog is open: each opening starts empty, with a fresh session list.
  return (
    <Dialog open={open} onClose={onClose} maxWidth="xs" fullWidth aria-labelledby="change-password-title">
      <ChangePasswordForm email={email} onClose={onClose} onChanged={onChanged} />
    </Dialog>
  );
}

function ChangePasswordForm({ email, onClose, onChanged }: { email: string; onClose(): void; onChanged(signedOut: number, taskwarrior: boolean): void }) {
  const engine = useEngine();
  const now = useNow();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [others, setOthers] = useState<SessionInfo[] | null>(null);
  const [kept, setKept] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<SessionInfo[]>({ op: "sessions" }).then(
      (list) => {
        if (!stale) setOthers(list.filter((s) => !s.current));
      },
      (e: unknown) => {
        if (!stale) setError(passwordErrorText(e));
      },
    );
    return () => {
      stale = true;
    };
  }, [engine]);

  const toggle = (id: number, ticked: boolean) =>
    setKept((k) => {
      const n = new Set(k);
      if (ticked) n.delete(id);
      else n.add(id);
      return n;
    });

  const submit = async () => {
    if (!engine || others === null) return;
    const revoked = others.filter((s) => !kept.has(s.id));
    const revoke = revoked.map((s) => s.id);
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "changePassword", current, next, revoke });
      onChanged(revoke.length, hasTaskwarrior(revoked));
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <DialogTitle id="change-password-title">Change password</DialogTitle>
      <Box
        component="form"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
          <TextField label="Current password" type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} fullWidth size="small" autoFocus disabled={busy} />
          <TextField label="New password" type="password" autoComplete="new-password" value={next} onChange={(e) => setNext(e.target.value)} fullWidth size="small" disabled={busy} />
          <StrengthMeter password={next} email={email} />
          {others !== null && others.length > 0 && (
            <Box component="fieldset" sx={{ border: 0, p: 0, m: 0, display: "flex", flexDirection: "column" }}>
              <Typography component="legend" variant="body2" color="text.secondary" sx={{ mb: 0.5 }}>
                Sign out these devices and tokens:
              </Typography>
              {others.map((s) => (
                <FormControlLabel
                  key={s.id}
                  control={<Checkbox value={String(s.id)} checked={!kept.has(s.id)} onChange={(e) => toggle(s.id, e.target.checked)} disabled={busy} />}
                  label={`${s.name}${s.kind === "token" ? " (token)" : ""}, last used ${relativeTime(s.last_used_ms, now, localTz())}`}
                />
              ))}
            </Box>
          )}
          {error && <Alert severity="error">{error}</Alert>}
        </DialogContent>
        <DialogActions>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button type="submit" variant="contained" disabled={busy || others === null || current === "" || !longEnough(next)}>
            Change
          </Button>
        </DialogActions>
      </Box>
    </>
  );
}
