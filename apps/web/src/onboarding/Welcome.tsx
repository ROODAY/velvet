import { useState } from "react";
import { Alert, Box, Button, Paper, Typography } from "@mui/material";
import { useEngine } from "../state/EngineProvider";
import { CreateKey, JoinFlow } from "./JoinFlow";

type Mode = "choose" | "create" | "join";

/** Shown instead of the board until this device has a mode: local only, or synced through Create or Join (design 5.4). */
export function Welcome({ onPaired }: { onPaired(): void }) {
  const engine = useEngine();
  const [mode, setMode] = useState<Mode>("choose");
  const [error, setError] = useState<string | null>(null);
  const back = () => {
    setMode("choose");
    setError(null);
  };

  const chooseLocal = async () => {
    if (!engine) return;
    try {
      await engine.call({ op: "setLocalOnly" });
      onPaired();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Box sx={{ minHeight: "100vh", display: "flex", alignItems: "center", justifyContent: "center", p: 2 }}>
      <Paper variant="outlined" sx={{ width: 480, maxWidth: "100%", p: 3, display: "flex", flexDirection: "column", gap: 2 }}>
        <Typography component="h1" variant="h5">
          Welcome to Prio
        </Typography>
        {mode === "choose" && (
          <>
            <Typography color="text.secondary">Your tasks are encrypted with a sync key that only you hold. Start a new one, join with a key from another device, or use Prio on this device only.</Typography>
            {error && <Alert severity="error">{error}</Alert>}
            <Button variant="contained" onClick={() => setMode("create")} disabled={!engine}>
              Create new key
            </Button>
            <Button variant="outlined" onClick={() => setMode("join")}>
              Join with existing key
            </Button>
            <Button onClick={() => void chooseLocal()} disabled={!engine}>
              Use on this device only
            </Button>
          </>
        )}
        {mode === "create" && <CreateKey onDone={onPaired} onBack={back} />}
        {mode === "join" && <JoinFlow onDone={onPaired} onBack={back} />}
      </Paper>
    </Box>
  );
}
