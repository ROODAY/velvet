import { useState } from "react";
import { Alert, Box, Button, Typography } from "@mui/material";
import type { TaskwarriorSetup } from "../engine/rpc";
import { useEngine } from "../state/EngineProvider";
import { CopyButton } from "./CopyButton";
import { PasswordPrompt } from "./PasswordPrompt";

/** One Taskwarrior setting: its name, its value and Copy. */
export function Setting({ name, value }: { name: string; value: string }) {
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
 * Settings → Account and devices → Taskwarrior: Set up Taskwarrior (behind the password) makes a token named
 * Taskwarrior and shows Taskwarrior's three settings for it, each with Copy, and Hide. The settings (the key among
 * them) live only in this component's state while shown: Hide and closing the dialog (which unmounts this) drop them.
 * `ready`: the account and `me` are known; `confirmed`: the address is confirmed (the server refuses the password check
 * until it is). `notice`: a line above the button (Taskwarrior was signed out). `onSetUp` runs after a token was made
 * (the devices list changed).
 */
export function TaskwarriorPanel({ ready, confirmed, notice, onSetUp }: { ready: boolean; confirmed: boolean; notice: string | null; onSetUp(): void }) {
  const engine = useEngine();
  const [asking, setAsking] = useState(false);
  const [shown, setShown] = useState<TaskwarriorSetup["settings"] | null>(null);

  const setUp = async (password: string) => {
    if (!engine) return;
    const r = await engine.call<TaskwarriorSetup>({ op: "setUpTaskwarrior", password });
    setShown(r.settings);
    setAsking(false);
    onSetUp();
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Typography variant="body2" color="text.secondary">
        Use Taskwarrior 3 with this account. Needs Taskwarrior 3.6 or later. Setting it up adds a device named Taskwarrior, which you can sign out from the devices list.
      </Typography>
      {notice !== null && shown === null && <Alert severity="info">{notice}</Alert>}
      {shown === null ? (
        <Box>
          <Button variant="outlined" disabled={!engine || !ready || !confirmed} onClick={() => setAsking(true)}>
            Set up Taskwarrior
          </Button>
        </Box>
      ) : (
        <>
          <Typography variant="body2">Add these lines to your taskrc, then run task sync:</Typography>
          <Box component="ul" aria-label="Taskwarrior settings" sx={{ listStyle: "none", m: 0, p: 0, display: "flex", flexDirection: "column", gap: 1 }}>
            <Setting name="sync.server.url" value={shown.server_url} />
            <Setting name="sync.server.client_id" value={shown.client_id} />
            <Setting name="sync.encryption_secret" value={shown.encryption_secret} />
          </Box>
          <Box>
            <Button onClick={() => setShown(null)}>Hide</Button>
          </Box>
        </>
      )}
      <PasswordPrompt open={asking} title="Set up Taskwarrior" confirmLabel="Set up" onSubmit={setUp} onClose={() => setAsking(false)} />
    </Box>
  );
}
