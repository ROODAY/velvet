import { useState } from "react";
import { Button, Dialog, DialogActions, DialogContent, DialogTitle, TextField } from "@mui/material";
import { EngineError } from "../engine/rpc";
import { errorText } from "../lib/errorText";

type Props = {
  open: boolean;
  title: string;
  initialName?: string;
  /** Resolves when saved; rejects with an EngineError (`duplicate_list_name` is shown inline). */
  onSubmit: (name: string) => Promise<void>;
  onClose: () => void;
};

export function ListNameDialog(props: Props) {
  // Remount the body per open so the field and error reset.
  return (
    <Dialog open={props.open} onClose={props.onClose} fullWidth maxWidth="xs">
      <Body {...props} />
    </Dialog>
  );
}

function Body({ title, initialName = "", onSubmit, onClose }: Props) {
  const [name, setName] = useState(initialName);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const trimmed = name.trim();

  const submit = async () => {
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      await onSubmit(trimmed);
    } catch (e) {
      if (e instanceof EngineError && e.kind === "duplicate_list_name") setError("A list with that name already exists");
      else setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <DialogTitle>{title}</DialogTitle>
      <DialogContent>
        <TextField
          autoFocus
          fullWidth
          margin="dense"
          variant="outlined"
          label="Enter name"
          value={name}
          error={error !== null}
          helperText={error ?? " "}
          onChange={(e) => {
            setName(e.target.value);
            setError(null);
          }}
        />
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>Cancel</Button>
        <Button type="submit" disabled={!trimmed || busy}>
          Done
        </Button>
      </DialogActions>
    </form>
  );
}
