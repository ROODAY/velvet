import { useState } from "react";
import { Alert, Box, FormControlLabel, Switch, Typography } from "@mui/material";
import type { Me } from "../engine/rpc";
import { useEngine } from "../state/EngineProvider";
import { CopyButton } from "./CopyButton";
import { passwordErrorText } from "./PasswordPrompt";

const OLD_KEY = "This account's key is from an older Prio, which Taskwarrior can't use. Replace the encryption key first.";

function Setting({ name, value }: { name: string; value: string }) {
  return (
    <Box component="li" sx={{ display: "flex", alignItems: "center", gap: 1 }}>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography variant="body2" sx={{ fontFamily: "monospace" }}>
          {name}
        </Typography>
        <Typography variant="body2" color="text.secondary" sx={{ fontFamily: "monospace", overflowWrap: "anywhere" }}>
          {value}
        </Typography>
      </Box>
      <CopyButton text={value} />
    </Box>
  );
}

/**
 * Settings → Account and devices → Taskwarrior: the Allow Taskwarrior switch and, while it is on, the Taskwarrior
 * settings for this account (`server`, and `me`'s client id; the key only by pointing at Show encryption key, and only
 * for a format-2 key). `me` null: not known (yet), the switch is off. `onChange` gets the new setting.
 */
export function TaskwarriorPanel({ server, me, onChange }: { server: string | null; me: Me | null; onChange(on: boolean): void }) {
  const engine = useEngine();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const on = me?.allow_taskwarrior ?? false;

  const set = async (next: boolean) => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      onChange(await engine.call<boolean>({ op: "setTaskwarrior", on: next }));
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      <Box>
        <FormControlLabel
          control={<Switch checked={on} disabled={!engine || me === null || busy} onChange={(e) => void set(e.target.checked)} />}
          label="Allow Taskwarrior"
        />
        <Typography variant="body2" color="text.secondary">
          Taskwarrior syncs this account with its client id, without signing in. Turning it off cuts every Taskwarrior at once.
        </Typography>
      </Box>
      {error && <Alert severity="error">{error}</Alert>}
      {on && me !== null && server !== null && (
        <>
          <Typography variant="body2">Taskwarrior's settings for this account:</Typography>
          <Box component="ul" aria-label="Taskwarrior settings" sx={{ listStyle: "none", m: 0, p: 0, display: "flex", flexDirection: "column", gap: 1 }}>
            <Setting name="sync.server.url" value={server} />
            <Setting name="sync.server.client_id" value={me.client_id} />
          </Box>
          {me.key_format === 2 ? (
            <Typography variant="body2">sync.encryption_secret: your encryption key's 43-character form (Show encryption key above)</Typography>
          ) : (
            <Alert severity="info">{OLD_KEY}</Alert>
          )}
        </>
      )}
    </Box>
  );
}
