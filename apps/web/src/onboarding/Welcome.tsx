import { useEffect, useState, type ReactNode } from "react";
import { Alert, Box, Button, Paper, Typography } from "@mui/material";
import { SignInFlow, type SignInStart } from "../account/SignInFlow";
import type { ServerInfo } from "../engine/rpc";
import { ownSyncUrl } from "../lib/server";
import { useEngine } from "../state/EngineProvider";
import { errorText } from "../lib/errorText";

/** The centred card the welcome screen and the link pages are drawn in. */
export function OnboardingCard({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Box sx={{ minHeight: "100vh", display: "flex", alignItems: "center", justifyContent: "center", p: 2 }}>
      <Paper variant="outlined" sx={{ width: 480, maxWidth: "100%", p: 3, display: "flex", flexDirection: "column", gap: 2 }}>
        <Typography component="h1" variant="h5">
          {title}
        </Typography>
        {children}
      </Paper>
    </Box>
  );
}

/**
 * Shown instead of the board until this device has a mode: local only, or signed in to an account. `onSigningIn`
 * says whether a sign-in flow is open (the caller keeps this screen up until `onPaired`, even once the device has an
 * account).
 */
export function Welcome({ onPaired, onSigningIn }: { onPaired(): void; onSigningIn?(open: boolean): void }) {
  const engine = useEngine();
  const [mode, setMode] = useState<"choose" | SignInStart>("choose");
  const [error, setError] = useState<string | null>(null);
  // What this site's server offers: whether anyone may create an account. "failed": it couldn't be reached.
  const [info, setInfo] = useState<ServerInfo | "failed" | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!engine) return;
    let stale = false;
    engine.call<ServerInfo>({ op: "serverInfo", server: ownSyncUrl(location.origin) }).then(
      (i) => {
        if (!stale) setInfo(i);
      },
      () => {
        if (!stale) setInfo("failed");
      },
    );
    return () => {
      stale = true;
    };
  }, [engine, attempt]);

  const retry = () => {
    setInfo(null);
    setAttempt((a) => a + 1);
  };

  const chooseLocal = async () => {
    if (!engine) return;
    try {
      await engine.call({ op: "setLocalOnly" });
      onPaired();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const back = () => {
    setMode("choose");
    setError(null);
  };

  useEffect(() => {
    onSigningIn?.(mode !== "choose");
  }, [mode, onSigningIn]);

  return (
    <OnboardingCard title="Welcome to Velvet">
      {mode === "choose" ? (
        <>
          <Typography color="text.secondary">Sign in to sync your tasks across devices, or use Velvet on this device only.</Typography>
          {info === "failed" && (
            <Alert
              severity="warning"
              action={
                <Button color="inherit" size="small" onClick={retry}>
                  Retry
                </Button>
              }
            >
              Couldn't reach the Velvet server. You can still use Velvet on this device only.
            </Alert>
          )}
          {error && <Alert severity="error">{error}</Alert>}
          {info !== null && info !== "failed" && info.signup !== "closed" && (
            <Button variant="contained" onClick={() => setMode("create")} disabled={!engine}>
              Create account
            </Button>
          )}
          <Button variant="outlined" onClick={() => setMode("signin")} disabled={!engine}>
            Sign in
          </Button>
          <Button variant="outlined" onClick={() => setMode("code")} disabled={!engine}>
            Set up with a code
          </Button>
          <Button onClick={() => void chooseLocal()} disabled={!engine}>
            Use on this device only
          </Button>
        </>
      ) : (
        <SignInFlow start={mode} onDone={onPaired} onBack={back} />
      )}
    </OnboardingCard>
  );
}
