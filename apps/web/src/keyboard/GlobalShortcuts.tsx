import { useEffect, useLayoutEffect, useRef } from "react";
import { useEngine } from "../state/EngineProvider";
import { undoLast } from "../state/undo";
import { useSnack } from "../tasks/Snackbar";
import { focusMainPanel, isTextEntry } from "./focus";

type Props = { onCreate(): void; onNewList(): void; onShortcuts(): void };

/** Application-wide shortcuts. Rows and list headers handle their own keys (TaskRow, ListCard). */
export function GlobalShortcuts({ onCreate, onNewList, onShortcuts }: Props) {
  const engine = useEngine();
  const snack = useSnack();
  const latest = useRef({ onCreate, onNewList, onShortcuts, engine, snack });
  useLayoutEffect(() => {
    latest.current = { onCreate, onNewList, onShortcuts, engine, snack };
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || isTextEntry(e.target)) return;
      // A dialog or menu is open: its own keys win.
      if (document.querySelector(".MuiModal-root")) return;
      const { onCreate, onNewList, onShortcuts, engine, snack } = latest.current;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && !e.altKey && !e.shiftKey && e.key === "/") {
        e.preventDefault();
        onShortcuts();
      } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (engine) void undoLast(engine, snack);
      } else if (mod && e.altKey && e.code === "Comma") {
        e.preventDefault();
        focusMainPanel();
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "c") {
        e.preventDefault();
        onCreate();
      } else if (!mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        onNewList();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);
  return null;
}
