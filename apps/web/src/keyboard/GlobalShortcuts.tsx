import { useEffect, useLayoutEffect, useRef } from "react";
import { useEngine } from "../state/EngineProvider";
import { undoLast } from "../state/undo";
import { useHideUndo, useSnack } from "../tasks/Snackbar";
import { SEARCH_FIELD_ID, closeSearch, leaveEditor, openSearch } from "../search/search";
import { focusMainPanel, isTextEntry } from "./focus";
import { isSearchKey } from "./platform";

type Props = { onCreate(): void; onNewList(): void; onShortcuts(): void };

/** Application-wide shortcuts. Rows and list headers handle their own keys (TaskRow, ListCard). */
export function GlobalShortcuts({ onCreate, onNewList, onShortcuts }: Props) {
  const engine = useEngine();
  const snack = useSnack();
  const hideUndo = useHideUndo();
  const latest = useRef({ onCreate, onNewList, onShortcuts, engine, snack, hideUndo });
  useLayoutEffect(() => {
    latest.current = { onCreate, onNewList, onShortcuts, engine, snack, hideUndo };
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing) return;
      // A dialog or menu is open: its own keys win.
      if (document.querySelector(".MuiModal-root")) return;
      const mod = e.ctrlKey || e.metaKey;
      // Ctrl+F (Cmd+F on a Mac) opens search from anywhere, a field too; pressed again in search's own field, it is the
      // browser's find.
      if (isSearchKey(e)) {
        const target = e.target as Element | null;
        if (target?.id === SEARCH_FIELD_ID) return;
        e.preventDefault();
        // In a task's editor: leave it as Esc does, which saves (search may replace the page, and the editor with it).
        if (target?.closest?.("[data-testid=task-editor]")) target.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
        openSearch();
        return;
      }
      if (isTextEntry(e.target)) return;
      const { onCreate, onNewList, onShortcuts, engine, snack, hideUndo } = latest.current;
      if (!mod && !e.altKey && !e.shiftKey && e.key === "Escape" && location.pathname === "/search") {
        // An editor open there, the focus tabbed out of it: Esc leaves the editor first (saving), as in it.
        if (!leaveEditor()) closeSearch();
      } else if (mod && !e.altKey && !e.shiftKey && e.key === "/") {
        e.preventDefault();
        onShortcuts();
      } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (!engine) return;
        hideUndo();
        // The change may be in a list out of sight, so success is said too.
        void undoLast(engine, snack, "Undone");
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
