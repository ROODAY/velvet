import { useEffect, useState } from "react";
import { Box, Typography } from "@mui/material";
import type { Strength } from "../engine/rpc";
import { useEngine } from "../state/EngineProvider";

/** The shortest password the forms accept (the server's minimum), in characters. */
export const MIN_PASSWORD = 8;

/** Whether `password` is long enough to submit. */
export const longEnough = (password: string): boolean => [...password].length >= MIN_PASSWORD;

const LEVELS = [
  { label: "Weak", color: "error.main" },
  { label: "Weak", color: "error.main" },
  { label: "Fair", color: "warning.main" },
  { label: "Good", color: "success.light" },
  { label: "Strong", color: "success.main" },
] as const;

const DEBOUNCE_MS = 150;

/**
 * How guessable `password` is: a 4-segment bar and a label, the warning and suggestions under it. Advice only: it
 * never blocks a submit, except that under {@link MIN_PASSWORD} characters it says so (the form disables submit).
 */
export function StrengthMeter({ password, email }: { password: string; email: string }) {
  const engine = useEngine();
  // The answer and the password it is for: an answer for a password that has since changed is never shown.
  const [answer, setAnswer] = useState<{ password: string; email: string; strength: Strength } | null>(null);
  const long = longEnough(password);

  useEffect(() => {
    if (!engine || !long) return;
    let stale = false;
    const timer = setTimeout(() => {
      engine.call<Strength>({ op: "strength", password, email }).then(
        (strength) => {
          if (!stale) setAnswer({ password, email, strength });
        },
        // Advice only: without an answer the bar stays empty.
        () => {},
      );
    }, DEBOUNCE_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [engine, password, email, long]);

  if (password === "") return null;
  if (!long) {
    return (
      <Typography variant="body2" color="text.secondary">
        At least {MIN_PASSWORD} characters.
      </Typography>
    );
  }
  const strength = answer !== null && answer.password === password && answer.email === email ? answer.strength : null;
  const score = strength === null ? null : Math.max(0, Math.min(4, strength.score));
  const level = score === null ? null : LEVELS[score];
  const filled = score === null ? 0 : Math.max(1, score);
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 0.5 }}>
      <Box sx={{ display: "flex", alignItems: "center", gap: 1 }}>
        <Box
          role="meter"
          aria-label="Password strength"
          aria-valuemin={0}
          aria-valuemax={4}
          aria-valuenow={score ?? 0}
          aria-valuetext={level?.label ?? "Checking"}
          sx={{ flex: 1, display: "grid", gridTemplateColumns: "repeat(4, 1fr)", gap: 0.5 }}
        >
          {[0, 1, 2, 3].map((i) => (
            <Box key={i} sx={{ height: 4, borderRadius: 2, bgcolor: i < filled && level ? level.color : "action.disabledBackground" }} />
          ))}
        </Box>
        <Typography variant="body2" sx={{ minWidth: 48, textAlign: "right" }}>
          {level?.label ?? ""}
        </Typography>
      </Box>
      {strength?.warning && (
        <Typography variant="body2" color="text.secondary" data-testid="strength-warning">
          {strength.warning}
        </Typography>
      )}
      {strength?.suggestions.map((s) => (
        <Typography key={s} variant="body2" color="text.secondary">
          {s}
        </Typography>
      ))}
    </Box>
  );
}
