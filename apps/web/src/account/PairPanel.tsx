import { useEffect, useState } from "react";
import { Alert, Box, Button, TextField, Typography } from "@mui/material";
import QRCode from "qrcode";
import { useEngine } from "../state/EngineProvider";
import { PAIR_WARNING, expiresInText, pairLeftMs } from "./devices";
import { passwordErrorText } from "./PasswordPrompt";
import { CopyButton } from "./CopyButton";

/**
 * Set up another device: "Show a setup code" makes a pairing code (10 minutes, single use) and shows it as a QR and as
 * text with Copy, the warning and a countdown. The code is dropped (from state too) on Hide, on expiry and when the
 * dialog closes (this unmounts). `onHidden` runs when a shown code goes away, for the device list to refresh.
 * `disabled`: no code can be made now (such as before the email is confirmed).
 */
export function PairPanel({ onHidden, disabled = false }: { onHidden(): void; disabled?: boolean }) {
  const engine = useEngine();
  const [shown, setShown] = useState<{ code: string; receivedMs: number; qr: string | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const [expired, setExpired] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());

  const show = async () => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    setExpired(false);
    try {
      const r = await engine.call<{ code: string }>({ op: "pairCode" });
      const received = Date.now();
      setNow(received);
      setShown({ code: r.code, receivedMs: received, qr: null });
    } catch (e) {
      setError(passwordErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  const code = shown?.code ?? null;
  useEffect(() => {
    if (code === null) return;
    let stale = false;
    QRCode.toDataURL(code, { margin: 2, width: 220, errorCorrectionLevel: "M" }).then(
      (qr) => {
        if (!stale) setShown((s) => (s !== null && s.code === code ? { ...s, qr } : s));
      },
      // No QR (it can't fail for a code this short); the text is still there. Nothing is logged: it holds the code.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [code]);

  // The countdown, on this page's clock from when the code arrived (never the server's clock against the page's); at
  // expiry the code goes.
  const receivedMs = shown?.receivedMs ?? null;
  useEffect(() => {
    if (receivedMs === null) return;
    const t = setInterval(() => {
      const n = Date.now();
      setNow(n);
      if (pairLeftMs(receivedMs, n) === 0) {
        setShown(null);
        setExpired(true);
        onHidden();
      }
    }, 1000);
    return () => clearInterval(t);
  }, [receivedMs, onHidden]);
  const left = receivedMs === null ? null : expiresInText(pairLeftMs(receivedMs, now));

  const hide = () => {
    setShown(null);
    onHidden();
  };

  if (shown === null || left === null) {
    return (
      <Box sx={{ display: "flex", flexDirection: "column", gap: 1, alignItems: "flex-start" }}>
        <Typography variant="body2" color="text.secondary">
          A setup code signs another device in to this account with its key: no password or key to type. It works once.
        </Typography>
        {expired && <Typography role="status">This code has expired.</Typography>}
        <Button variant="outlined" disabled={!engine || busy || disabled} onClick={() => void show()}>
          Show a setup code
        </Button>
        {error && <Alert severity="error">{error}</Alert>}
      </Box>
    );
  }

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Alert severity="warning">{PAIR_WARNING}</Alert>
      {shown.qr !== null && <Box component="img" src={shown.qr} alt="QR code of the setup code" sx={{ width: 220, height: 220, alignSelf: "center", bgcolor: "#fff" }} />}
      <Box sx={{ display: "flex", gap: 1, alignItems: "flex-start" }}>
        <TextField
          label="Setup code"
          value={shown.code}
          multiline
          fullWidth
          size="small"
          slotProps={{ htmlInput: { readOnly: true, spellCheck: false }, input: { sx: { fontFamily: "monospace", fontSize: 12, overflowWrap: "anywhere" } } }}
          onFocus={(e) => e.target.select()}
        />
        <CopyButton text={shown.code} />
      </Box>
      <Box sx={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 1 }}>
        <Typography variant="body2" color="text.secondary">
          {left}
        </Typography>
        <Button onClick={hide}>Hide</Button>
      </Box>
    </Box>
  );
}
