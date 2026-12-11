import { useEffect, useState } from "react";
import { Alert, Box, Button, Checkbox, FormControlLabel, TextField, Typography } from "@mui/material";
import type { RotateOutcome, SyncState } from "../engine/rpc";
import { changesAdded } from "../engine/signin";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { CopyButton } from "./CopyButton";
import { PasswordPrompt } from "./PasswordPrompt";
import { SAVE_WORDS, WordsGrid } from "./SignInFlow";

export const ROTATION_WARNING =
  "Replacing the encryption key protects future data only: anyone who synced with the old key keeps what they have. Your other devices are signed out, and each needs the new key to sign in again.";
const REPLACING = "Replacing the key… This can take a minute for a large account.";
const UNKNOWN = "Couldn't tell whether the key was replaced. Prio keeps the new key on this device and finishes when the server answers.";
const TASKWARRIOR_OFF = "Allow Taskwarrior was turned off. Turn it on again for the new settings.";
/** An adopted pending key, short (the app's notice): the panel adds where to find the words. */
export const KEY_ADOPTED = "Your key replacement went through: this device now uses the new key.";
const FINISHED = "Your key replacement went through: this device now uses the new key. Your other devices need its words to sign in again: Show encryption key to see them.";
const EARLIER = "An earlier key replacement from this device had gone through, so no new one was started. This is its key.";

/** A key replacement is pending (this device's or another's): sync waits until it is cancelled (or finishes). */
export const rotationPending = (s: SyncState) => s.status === "rotation_in_progress" || s.status === "rotation_unfinished";

/** "Cancel the key replacement": the password, then `rotateAbort` (this device's or another's pending replacement). */
export function CancelRotation() {
  const engine = useEngine();
  const [asking, setAsking] = useState(false);
  const cancel = async (password: string) => {
    if (!engine) return;
    await engine.call({ op: "rotateAbort", password });
    setAsking(false);
  };
  return (
    <Box>
      <Button variant="outlined" disabled={!engine} onClick={() => setAsking(true)}>
        Cancel the key replacement
      </Button>
      <PasswordPrompt
        open={asking}
        title="Cancel the key replacement?"
        message="The account keeps its current key, and sync goes on with it."
        confirmLabel="Cancel the replacement"
        onSubmit={cancel}
        onClose={() => setAsking(false)}
      />
    </Box>
  );
}

type Shown = { kind: "key"; words: string; raw: string } | { kind: "replaced"; words: string; applied: number; earlier: boolean; taskwarrior: boolean };

/**
 * Settings → Account and devices → Encryption key: Show encryption key (behind the password: its 24 words and its
 * 43-character form, each with Copy; Hide), Replace encryption key (the warning, the password, then the new words),
 * and, while a replacement is pending, Cancel the key replacement. The key and the words live only in this
 * component's state while shown: Hide, Done and closing the dialog (which unmounts this) drop them.
 * `taskwarrior`: Allow Taskwarrior is on (a replacement turns it off, and says so). `onReplaced` runs after a
 * replacement went through (the account's client id, its key format and its devices changed). `ready`: the account
 * and `me` are known (so `taskwarrior` is right); `confirmed`: the address is confirmed (the server refuses the
 * password check until it is).
 *
 * After an unknown outcome the warning stays until the worker says this device's pending key settled (the sync state's
 * one-shot `keySettled`: adopted by a sync or by Cancel, or dropped); then `onReplaced` runs, and an adopted key
 * says so (also when it settles while the panel is open without having seen the unknown outcome).
 */
export function KeyPanel({ taskwarrior, ready, confirmed, onReplaced }: { taskwarrior: boolean; ready: boolean; confirmed: boolean; onReplaced(): void }) {
  const engine = useEngine();
  const syncState = useSyncState();
  const [asking, setAsking] = useState<"show" | "replace" | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  const [saved, setSaved] = useState(false);
  // An unknown outcome: whether Taskwarrior was on before it.
  const [unknown, setUnknown] = useState<{ taskwarrior: boolean } | null>(null);
  const [finished, setFinished] = useState<{ taskwarrior: boolean; applied: number } | null>(null);
  // Bumped when the pending key settled: the account is read again.
  const [settles, setSettles] = useState(0);
  const [seen, setSeen] = useState(syncState);
  if (syncState !== seen) {
    setSeen(syncState);
    if (syncState.keySettled !== undefined) {
      if (syncState.keySettled === "adopted") setFinished({ taskwarrior: unknown?.taskwarrior ?? taskwarrior, applied: syncState.applied ?? 0 });
      setUnknown(null);
      setSettles((n) => n + 1);
    }
  }
  useEffect(() => {
    if (settles > 0) onReplaced();
  }, [settles, onReplaced]);

  const show = async (password: string) => {
    if (!engine) return;
    const k = await engine.call<{ words: string; raw: string }>({ op: "showKey", password });
    setShown({ kind: "key", words: k.words, raw: k.raw });
    setAsking(null);
  };

  const replace = async (password: string) => {
    if (!engine) return;
    setUnknown(null);
    setFinished(null);
    const r = await engine.call<RotateOutcome>({ op: "rotateKey", password });
    setAsking(null);
    if (r.outcome === "unknown") {
      setUnknown({ taskwarrior });
      return;
    }
    setSaved(false);
    setShown({ kind: "replaced", words: r.words, applied: r.applied, earlier: r.earlier, taskwarrior });
    onReplaced();
  };

  const hide = () => {
    setShown(null);
    setSaved(false);
  };

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      {shown === null && (
        <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
          <Button variant="outlined" disabled={!engine || !ready || !confirmed} onClick={() => setAsking("show")}>
            Show encryption key
          </Button>
          <Button color="error" disabled={!engine || !ready || !confirmed} onClick={() => setAsking("replace")}>
            Replace encryption key
          </Button>
        </Box>
      )}
      {unknown !== null && shown === null && <Alert severity="warning">{UNKNOWN}</Alert>}
      {finished !== null && shown === null && (
        <Alert severity="info" onClose={() => setFinished(null)}>
          {FINISHED}
          {finished.applied > 0 && ` ${changesAdded(finished.applied)}`}
          {finished.taskwarrior && ` ${TASKWARRIOR_OFF}`}
        </Alert>
      )}
      {rotationPending(syncState) && <CancelRotation />}

      {shown?.kind === "key" && (
        <>
          <Typography>Your encryption key, as 24 words:</Typography>
          <WordsGrid words={shown.words} />
          <Box>
            <CopyButton text={shown.words} />
          </Box>
          <Box sx={{ display: "flex", gap: 1, alignItems: "flex-start" }}>
            <TextField
              label="43-character key"
              value={shown.raw}
              fullWidth
              size="small"
              slotProps={{ htmlInput: { readOnly: true, spellCheck: false }, input: { sx: { fontFamily: "monospace", fontSize: 13 } } }}
              onFocus={(e) => e.target.select()}
            />
            <CopyButton text={shown.raw} />
          </Box>
          <Alert severity="warning">{SAVE_WORDS}</Alert>
          <Box>
            <Button onClick={hide}>Hide</Button>
          </Box>
        </>
      )}

      {shown?.kind === "replaced" && (
        <>
          {shown.earlier && <Alert severity="info">{EARLIER}</Alert>}
          <Typography>Your new encryption key, as 24 words:</Typography>
          <WordsGrid words={shown.words} />
          <Box>
            <CopyButton text={shown.words} />
          </Box>
          <Alert severity="warning">{SAVE_WORDS}</Alert>
          {shown.applied > 0 && <Typography>{changesAdded(shown.applied)}</Typography>}
          {shown.taskwarrior && <Typography>{TASKWARRIOR_OFF}</Typography>}
          <FormControlLabel control={<Checkbox checked={saved} onChange={(e) => setSaved(e.target.checked)} />} label="I've saved them" />
          <Box>
            <Button variant="contained" disabled={!saved} onClick={hide}>
              Done
            </Button>
          </Box>
        </>
      )}

      <PasswordPrompt open={asking === "show"} title="Show encryption key" confirmLabel="Show" onSubmit={show} onClose={() => setAsking(null)} />
      <PasswordPrompt
        open={asking === "replace"}
        title="Replace encryption key?"
        message={ROTATION_WARNING}
        confirmLabel="Replace key"
        destructive
        busyText={REPLACING}
        onSubmit={replace}
        onClose={() => setAsking(null)}
      />
    </Box>
  );
}
