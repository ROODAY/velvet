import { useEffect, useLayoutEffect, useRef } from "react";
import { useRun } from "../state/useRun";
import { focusMainPanel, isTextEntry } from "./focus";

type Props = { onCreate(): void; onNewList(): void; onShortcuts(): void };

/** Application-wide shortcuts. Rows and list headers handle their own keys (TaskRow, ListCard). */
export function GlobalShortcuts({ onCreate, onNewList, onShortcuts }: Props) {
  const run = useRun();
  const latest = useRef({ onCreate, onNewList, onShortcuts, run });
  useLayoutEffect(() => {
    latest.current = { onCreate, onNewList, onShortcuts, run };
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || isTextEntry(e.target)) return;
      // A dialog or menu is open: its own keys win.
      if (document.querySelector(".MuiModal-root")) return;
      const { onCreate, onNewList, onShortcuts, run } = latest.current;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && !e.altKey && !e.shiftKey && e.key === "/") {
        e.preventDefault();
        onShortcuts();
      } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "z") {
        e.preventDefault();
        void run("Undo");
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
