import { useEffect, useState } from "react";
import { Alert, Box, Button, TextField } from "@mui/material";
import QRCode from "qrcode";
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

/** Settings: a button that reveals the stored key, its Copy button and its QR code. */
export function KeyPanel() {
  const engine = useEngine();
  const [key, setKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reveal = async () => {
    try {
      setKey(await engine!.call<string | null>({ op: "showKey" }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  if (key === null)
    return (
      <Box>
        <Button variant="outlined" onClick={() => void reveal()} disabled={!engine}>
          Show key
        </Button>
        {error && (
          <Alert severity="error" sx={{ mt: 1 }}>
            {error}
          </Alert>
        )}
      </Box>
    );
  return (
    <Box>
      <KeyDisplay value={key} qr />
      <Button onClick={() => setKey(null)} sx={{ mt: 1 }}>
        Hide key
      </Button>
    </Box>
  );
}
