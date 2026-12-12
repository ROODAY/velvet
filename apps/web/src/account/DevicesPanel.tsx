import { useEffect, useState } from "react";
import { Alert, Box, Button, List, ListItem, Typography } from "@mui/material";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { useNow } from "../app/SyncStatus";
import { EngineError, type SessionInfo } from "../engine/rpc";
import { fullDate, localTz, relativeTime } from "../lib/dateLabels";
import { useEngine } from "../state/EngineProvider";
import { scopesText, tokenExpiryText } from "./devices";
import { passwordErrorText } from "./PasswordPrompt";

/**
 * The account's devices and tokens: name ("This device" for this one), kind, last used, created, and a token's scopes
 * and expiry. Every other row has Revoke (after "Sign <name> out?"); this one has none (Sign out is in Account). The
 * list is read again when `version` changes and after each revoke. `unconfirmed`: the server refuses the list until
 * the email is confirmed, so it isn't asked for (the section says so instead).
 */
export function DevicesPanel({ version, unconfirmed }: { version: number; unconfirmed: boolean }) {
  const engine = useEngine();
  const now = useNow();
  const tz = localTz();
  const [list, setList] = useState<SessionInfo[] | null>(null);
  const [reads, setReads] = useState(0);
  const [revoking, setRevoking] = useState<SessionInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!engine || unconfirmed) return;
    let stale = false;
    engine.call<SessionInfo[]>({ op: "sessions" }).then(
      (l) => {
        if (stale) return;
        // This device first, then the most recently used.
        setList([...l].sort((a, b) => Number(b.current) - Number(a.current) || b.last_used_ms - a.last_used_ms));
      },
      (e: unknown) => {
        // Unconfirmed (found out before the dialog knew): the section says so.
        if (!stale && !(e instanceof EngineError && e.kind === "email_unconfirmed")) setError(passwordErrorText(e));
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, version, reads, unconfirmed]);

  const revoke = async (s: SessionInfo) => {
    if (!engine || busy) return;
    setBusy(true);
    setError(null);
    try {
      await engine.call({ op: "revokeSession", sessionId: s.id });
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
      setRevoking(null);
      setReads((n) => n + 1);
    }
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      {list !== null && !unconfirmed && (
        <List aria-label="Devices and tokens" disablePadding>
          {list.map((s) => (
            <ListItem
              key={s.id}
              disableGutters
              divider
              secondaryAction={
                s.current ? undefined : (
                  <Button size="small" color="error" disabled={busy} onClick={() => setRevoking(s)}>
                    Revoke
                  </Button>
                )
              }
            >
              <Box sx={{ display: "flex", flexDirection: "column", pr: s.current ? 0 : 10, minWidth: 0 }}>
                <Typography sx={{ overflowWrap: "anywhere" }}>
                  {s.name}
                  {s.current && (
                    <Typography component="span" color="text.secondary">
                      {" "}
                      · This device
                    </Typography>
                  )}
                </Typography>
                <Typography variant="body2" color="text.secondary">
                  {s.kind === "token" ? "Token" : "Device"} · Last used {relativeTime(s.last_used_ms, now, tz)} · Created {fullDate(s.created_ms, tz)}
                </Typography>
                {s.kind === "token" && (
                  <Typography variant="body2" color="text.secondary">
                    {scopesText(s.scopes)} · {tokenExpiryText(s.expires_ms, tz)}
                  </Typography>
                )}
              </Box>
            </ListItem>
          ))}
        </List>
      )}
      {error && <Alert severity="error">{error}</Alert>}
      <ConfirmDialog
        open={revoking !== null}
        title={revoking ? `Sign ${revoking.name} out?` : ""}
        message={revoking?.kind === "token" ? "The token stops working at once." : "It stops syncing until it signs in again. Its tasks stay on it."}
        confirmLabel="Sign out"
        destructive
        busy={busy}
        onConfirm={() => revoking && void revoke(revoking)}
        onClose={() => setRevoking(null)}
      />
    </Box>
  );
}
