import { useState, type ReactNode } from "react";
import { Alert, Box, Button, CircularProgress, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, TextField } from "@mui/material";
import { BUSY_TEXT, EngineError } from "../engine/rpc";

export const WRONG_PASSWORD = "That password isn't right.";

/**
 * A failed account request as a sentence: the server's `wrong_password` in Prio's words, invalid input without its
 * prefix, anything else as it came.
 */
export function passwordErrorText(e: unknown): string {
  if (e instanceof EngineError && e.code === "wrong_password") return WRONG_PASSWORD;
  if (e instanceof EngineError && e.code === "busy") return BUSY_TEXT;
  const m = e instanceof Error ? e.message : String(e);
  // The core's "invalid input: " prefix is for logs: the person reads the sentence after it.
  const other = /^invalid input: (.*)$/s.exec(m)?.[1];
  if (other === undefined) return m;
  const t = other.charAt(0).toUpperCase() + other.slice(1);
  return /[.!?]$/.test(t) ? t : `${t}.`;
}

type Props = {
  open: boolean;
  title: string;
  /** What the action does, above the field. */
  message?: string;
  confirmLabel: string;
  /** Styles the confirm button as destructive (error colour). */
  destructive?: boolean;
  /** Shown under the message (such as an Export button to use first). */
  children?: ReactNode;
  /** Shown, with a spinner, while the action runs (for an action that can take a while). */
  busyText?: string;
  /** Runs the action with the password; a rejection is shown in the prompt, which stays open. */
  onSubmit(password: string): Promise<void>;
  onClose(): void;
};

/** Asks for the account's password before an action that needs it (delete the account, show or replace the key). */
export function PasswordPrompt({ open, title, message, confirmLabel, destructive = false, children, busyText, onSubmit, onClose }: Props) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const close = () => {
    if (busy) return;
    setPassword("");
    setError(null);
    onClose();
  };

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await onSubmit(password);
      setPassword("");
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onClose={close} maxWidth="xs" fullWidth>
      <DialogTitle>{title}</DialogTitle>
      <Box
        component="form"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 2 }}>
          {message && <DialogContentText>{message}</DialogContentText>}
          {children}
          <TextField label="Password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} fullWidth size="small" autoFocus disabled={busy} />
          {busy && busyText && (
            <Box role="status" sx={{ display: "flex", alignItems: "center", gap: 1.5 }}>
              <CircularProgress size={20} />
              <DialogContentText>{busyText}</DialogContentText>
            </Box>
          )}
          {error && <Alert severity="error">{error}</Alert>}
        </DialogContent>
        <DialogActions>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button type="submit" color={destructive ? "error" : "primary"} variant={destructive ? "contained" : "text"} disabled={busy || password === ""}>
            {confirmLabel}
          </Button>
        </DialogActions>
      </Box>
    </Dialog>
  );
}
