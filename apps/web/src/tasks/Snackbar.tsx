import { createContext, useCallback, useContext, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button, Snackbar as MuiSnackbar, SnackbarContent } from "@mui/material";
import { useEngine } from "../state/EngineProvider";
import { undoLast } from "../state/undo";

type Toast = { id: number; message: string; undo: boolean; open: boolean };
/** `onUndone`: called when the change the Undo button is for was undone, with the button or Ctrl+Z. */
type ShowSnack = (message: string, opts?: { undo?: boolean; onUndone?(): void }) => void;

const SnackContext = createContext<ShowSnack | null>(null);
const HideUndoContext = createContext<(() => void) | null>(null);
const UndoContext = createContext<((done?: string) => void) | null>(null);
const HostContext = createContext<((el: HTMLElement | null) => void) | null>(null);

const AUTO_HIDE_MS = 5000;
/** For a long message (what a key change left out): time to read it. */
const LONG_AUTO_HIDE_MS = 10_000;

/** Shows the one bottom-left snackbar; a new message replaces the current one. */
export function useSnack(): ShowSnack {
  const show = useContext(SnackContext);
  if (!show) throw new Error("useSnack must be used inside SnackProvider");
  return show;
}

/**
 * Hides the snackbar if it has an Undo button, and leaves a plain message. Undo reverts the newest command, so call this
 * with each new one: the button would undo that, not what the message says.
 */
export function useHideUndo(): () => void {
  const hide = useContext(HideUndoContext);
  if (!hide) throw new Error("useHideUndo must be used inside SnackProvider");
  return hide;
}

/** Undoes the last change, and says `done` if given (`undoLast`). */
export function useUndo(): (done?: string) => void {
  const undo = useContext(UndoContext);
  if (!undo) throw new Error("useUndo must be used inside SnackProvider");
  return undo;
}

/**
 * A ref for a dialog that shows messages with Undo while it is open: the snackbar is drawn in it. Elsewhere on the page,
 * the keyboard and a screen reader can't reach it behind the dialog.
 */
export function useSnackHost(): (el: HTMLElement | null) => void {
  const host = useContext(HostContext);
  if (!host) throw new Error("useSnackHost must be used inside SnackProvider");
  return host;
}

export function SnackProvider({ children }: { children: ReactNode }) {
  const engine = useEngine();
  const [toast, setToast] = useState<Toast | null>(null);
  const [host, setHost] = useState<HTMLElement | null>(null);

  /** The newest command's, until the next one (`hideUndo`): Ctrl+Z works after the snackbar has gone. */
  const onUndone = useRef<(() => void) | undefined>(undefined);

  const show = useCallback<ShowSnack>((message, opts) => {
    if (opts?.undo) onUndone.current = opts.onUndone;
    setToast((t) => ({ id: (t?.id ?? 0) + 1, message, undo: opts?.undo ?? false, open: true }));
  }, []);
  const close = () => setToast((t) => t && { ...t, open: false });
  const hideUndo = useCallback(() => {
    onUndone.current = undefined;
    setToast((t) => (t?.undo && t.open ? { ...t, open: false } : t));
  }, []);
  const undo = useCallback(
    (done?: string) => {
      if (!engine) return;
      const then = onUndone.current;
      hideUndo();
      void undoLast(engine, show, done).then((undone) => undone && then?.());
    },
    [engine, show, hideUndo],
  );

  const snackbar = (
    <MuiSnackbar
      // A new id remounts the snackbar so its timer restarts for the replacement message.
      key={toast?.id}
      open={toast?.open ?? false}
      autoHideDuration={(toast?.message.length ?? 0) > 100 ? LONG_AUTO_HIDE_MS : AUTO_HIDE_MS}
      onClose={(_e, reason) => {
        if (reason !== "clickaway") close();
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
            // While it fades out, a second click would undo an older command.
            <Button size="small" onClick={() => toast.open && undo()} sx={(t) => ({ color: t.palette.mode === "dark" ? "#6d28d9" : "#a78bfa", textTransform: "none", fontWeight: 500 })}>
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
  );
  return (
    <SnackContext value={show}>
      <HideUndoContext value={hideUndo}>
        <UndoContext value={undo}>
          <HostContext value={setHost}>{children}</HostContext>
        </UndoContext>
      </HideUndoContext>
      {host ? createPortal(snackbar, host) : snackbar}
    </SnackContext>
  );
}
