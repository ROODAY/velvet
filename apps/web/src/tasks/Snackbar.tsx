import { createContext, useCallback, useContext, useState, type ReactNode } from "react";
import { Button, Snackbar as MuiSnackbar, SnackbarContent } from "@mui/material";
import { useEngine } from "../state/EngineProvider";
import { undoLast } from "../state/undo";

type Toast = { id: number; message: string; undo: boolean };
type ShowSnack = (message: string, opts?: { undo?: boolean }) => void;

const SnackContext = createContext<ShowSnack | null>(null);

const AUTO_HIDE_MS = 5000;
/** For a long message (what a key change left out): time to read it. */
const LONG_AUTO_HIDE_MS = 10_000;

/** Shows the one bottom-left snackbar; a new message replaces the current one. */
export function useSnack(): ShowSnack {
  const show = useContext(SnackContext);
  if (!show) throw new Error("useSnack must be used inside SnackProvider");
  return show;
}

export function SnackProvider({ children }: { children: ReactNode }) {
  const engine = useEngine();
  const [toast, setToast] = useState<Toast | null>(null);
  const [open, setOpen] = useState(false);

  const show = useCallback<ShowSnack>((message, opts) => {
    setToast((t) => ({ id: (t?.id ?? 0) + 1, message, undo: opts?.undo ?? false }));
    setOpen(true);
  }, []);

  const undo = () => {
    setOpen(false);
    if (engine) void undoLast(engine, show);
  };

  return (
    <SnackContext value={show}>
      {children}
      <MuiSnackbar
        // A new id remounts the snackbar so its timer restarts for the replacement message.
        key={toast?.id}
        open={open}
        autoHideDuration={(toast?.message.length ?? 0) > 100 ? LONG_AUTO_HIDE_MS : AUTO_HIDE_MS}
        onClose={(_e, reason) => {
          if (reason !== "clickaway") setOpen(false);
        }}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
      >
        <SnackbarContent
          data-testid="snackbar"
          // Clicking the snackbar (Undo) is not a click outside an open inline editor.
          data-keep-editor=""
          message={toast?.message}
          action={
            toast?.undo ? (
              <Button size="small" onClick={undo} sx={(t) => ({ color: t.palette.mode === "dark" ? "#6d28d9" : "#a78bfa", textTransform: "none", fontWeight: 500 })}>
                Undo
              </Button>
            ) : undefined
          }
          sx={(t) => ({
            bgcolor: t.palette.mode === "dark" ? "#e3e3e3" : "#303030",
            color: t.palette.mode === "dark" ? "#1f1f1f" : "#f2f2f2",
            boxShadow: t.shadows[6],
          })}
        />
      </MuiSnackbar>
    </SnackContext>
  );
}
