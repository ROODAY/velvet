import { useState } from "react";
import { Box, Button, Typography } from "@mui/material";
import { CreateKey, JoinFlow } from "../onboarding/JoinFlow";
import { useEngine } from "../state/EngineProvider";

type Step = "off" | "choose" | "create" | "join";

/** Settings while this device is local only: "Turn on sync", then Create or Join, as on the Welcome screen. */
export function SyncPanel() {
  const engine = useEngine();
  const [step, setStep] = useState<Step>("off");
  const back = () => setStep("choose");
  // Once the join succeeds the worker reports a sync state, the device mode becomes synced and Settings shows the key panel.
  const done = () => setStep("off");

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Typography color="text.secondary">Sync is off on this device. Your tasks are stored only here.</Typography>
      {step === "off" && (
        <Box>
          <Button variant="outlined" disabled={!engine} onClick={() => setStep("choose")}>
            Turn on sync
          </Button>
        </Box>
      )}
      {step === "choose" && (
        <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
          <Button variant="contained" onClick={() => setStep("create")}>
            Create new key
          </Button>
          <Button variant="outlined" onClick={() => setStep("join")}>
            Join with existing key
          </Button>
          <Button onClick={() => setStep("off")}>Cancel</Button>
        </Box>
      )}
      {step === "create" && <CreateKey onDone={done} onBack={back} />}
      {step === "join" && <JoinFlow onDone={done} onBack={back} />}
    </Box>
  );
}
