import { useEffect, useState } from "react";
import { Alert, Box, Button, TextField, Typography } from "@mui/material";
import QRCode from "qrcode";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { buildJoinLink } from "../lib/joinLink";
import { useEngine } from "../state/EngineProvider";

export const KEY_WARNING = "Save this key in your password manager. If you lose it and every device, your tasks can't be recovered.";

/** The key in a read-only field with a Copy button and the warning; with a `server`, that server and a QR code of the join link for both. */
export function KeyDisplay({ value, server = null }: { value: string; server?: string | null }) {
  const [copied, setCopied] = useState(false);
  const [qrUrl, setQrUrl] = useState<string | null>(null);

  useEffect(() => {
    if (server === null) return;
    let stale = false;
    QRCode.toDataURL(buildJoinLink(server, value), { margin: 2, width: 220, errorCorrectionLevel: "M" }).then(
      (url) => {
        if (!stale) setQrUrl(url);
      },
      (e: unknown) => console.error("qr failed", e),
    );
    return () => {
      stale = true;
    };
  }, [server, value]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard blocked: the key is selectable in the field.
    }
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Alert severity="warning">{KEY_WARNING}</Alert>
      <Box sx={{ display: "flex", gap: 1, alignItems: "flex-start" }}>
        <TextField
          label="Sync key"
          value={value}
          multiline
          fullWidth
          size="small"
          slotProps={{ input: { readOnly: true, sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
          onFocus={(e) => e.target.select()}
        />
        <Button onClick={() => void copy()} sx={{ flexShrink: 0 }}>
          {copied ? "Copied" : "Copy"}
        </Button>
      </Box>
      {server !== null && <Typography sx={{ overflowWrap: "anywhere" }}>Server: {server}</Typography>}
      {server !== null && qrUrl && <Box component="img" src={qrUrl} alt="QR code to join this account" sx={{ width: 220, height: 220, alignSelf: "center", bgcolor: "#fff" }} />}
    </Box>
  );
}

/** Settings: a button that reveals the stored key, its Copy button and its QR code, and one that turns sync off on this device. */
export function KeyPanel() {
  const engine = useEngine();
  const [key, setKey] = useState<{ key: string; server: string | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);

  const reveal = async () => {
    try {
      const k = await engine!.call<string | null>({ op: "showKey" });
      const { server } = await engine!.call<{ server: string | null }>({ op: "serverInfo" });
      setKey(k === null ? null : { key: k, server });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  // Only the key is forgotten; the tasks stay and the device becomes local only (Settings then offers "Turn on sync").
  const forget = async () => {
    setConfirming(false);
    try {
      await engine!.call({ op: "clearKey" });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
      {key === null ? (
        <Box>
          <Button variant="outlined" onClick={() => void reveal()} disabled={!engine}>
            Show key
          </Button>
        </Box>
      ) : (
        <Box>
          <KeyDisplay value={key.key} server={key.server} />
          <Button onClick={() => setKey(null)} sx={{ mt: 1 }}>
            Hide key
          </Button>
        </Box>
      )}
      <Box>
        <Button color="error" onClick={() => setConfirming(true)} disabled={!engine}>
          Turn off sync on this device
        </Button>
      </Box>
      {error && <Alert severity="error">{error}</Alert>}
      <ConfirmDialog
        open={confirming}
        title="Turn off sync on this device?"
        message="Tasks stay on this device and on the server. This device stops syncing until you turn sync on again with your key."
        confirmLabel="Turn off sync"
        onConfirm={() => void forget()}
        onClose={() => setConfirming(false)}
      />
    </Box>
  );
}
