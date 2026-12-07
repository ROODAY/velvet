import { useEffect, useState } from "react";
import { Alert, Box, Button, TextField } from "@mui/material";
import QRCode from "qrcode";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { useEngine } from "../state/EngineProvider";

export const KEY_WARNING = "Save this key in your password manager. If you lose it and every device, your tasks can't be recovered.";

/** The key in a read-only field with a Copy button and the warning; optionally a QR code of it. */
export function KeyDisplay({ value, qr = false }: { value: string; qr?: boolean }) {
  const [copied, setCopied] = useState(false);
  const [qrUrl, setQrUrl] = useState<string | null>(null);

  useEffect(() => {
    if (!qr) return;
    let stale = false;
    QRCode.toDataURL(value, { margin: 2, width: 220, errorCorrectionLevel: "M" }).then(
      (url) => {
        if (!stale) setQrUrl(url);
      },
      (e: unknown) => console.error("qr failed", e),
    );
    return () => {
      stale = true;
    };
  }, [qr, value]);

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
      {qr && qrUrl && <Box component="img" src={qrUrl} alt="QR code of the sync key" sx={{ width: 220, height: 220, alignSelf: "center", bgcolor: "#fff" }} />}
    </Box>
  );
}

/** Settings: a button that reveals the stored key, its Copy button and its QR code, and one that turns sync off on this device. */
export function KeyPanel() {
  const engine = useEngine();
  const [key, setKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);

  const reveal = async () => {
    try {
      setKey(await engine!.call<string | null>({ op: "showKey" }));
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
          <KeyDisplay value={key} qr />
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
