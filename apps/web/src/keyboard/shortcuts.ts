import { searchKeys } from "./platform";

/** The shortcuts the dialog lists: exactly the ones implemented (see TaskRow, ListCard and GlobalShortcuts). */
export type ShortcutSection = { title: string; items: { label: string; keys: string }[] };

export const SHORTCUTS: ShortcutSection[] = [
  {
    title: "Navigation",
    items: [
      { label: "Focus previous", keys: "Up" },
      { label: "Focus next", keys: "Down" },
      { label: "Focus first", keys: "Home" },
      { label: "Focus last", keys: "End" },
    ],
  },
  {
    title: "Task actions",
    items: [
      { label: "Create", keys: "C" },
      { label: "Mark complete/incomplete", keys: "Space" },
      { label: "Edit", keys: "Return, Enter" },
      { label: "Delete", keys: "Backspace, Delete" },
      { label: "Move task up/down", keys: "Ctrl+Up/Down" },
      { label: "Move task to top/bottom", keys: "Ctrl+Shift+Up/Down" },
      { label: "Indent", keys: "Ctrl+]" },
      { label: "Unindent", keys: "Ctrl+[" },
      { label: "Add to Starred", keys: "S, +, =" },
      { label: "Remove from Starred", keys: "S, -" },
      { label: "Set priority to high, medium, low or none", keys: "1, 2, 3, 0" },
      { label: "Focus task list", keys: "Left" },
      { label: "Open menu", keys: "Period, V" },
    ],
  },
  {
    title: "Editing tasks",
    items: [
      { label: "Exit edit mode", keys: "Esc, Shift+Enter/Return" },
      { label: "Add a task", keys: "Return" },
      { label: "Add a subtask", keys: "Ctrl+Alt+Return" },
    ],
  },
  {
    title: "List actions",
    items: [
      { label: "Move list up/down", keys: "Ctrl+Up/Down" },
      { label: "Move list to top/bottom", keys: "Ctrl+Shift+Up/Down" },
      { label: "Print list", keys: "Ctrl+P" },
      { label: "New list", keys: "L" },
      { label: "Add a task", keys: "Return, Enter" },
      { label: "Focus first task", keys: "Right" },
      { label: "Focus tabs", keys: "Left" },
      { label: "Open menu", keys: "Period, V" },
    ],
  },
  {
    title: "Application",
    items: [
      { label: "Search", keys: searchKeys() },
      { label: "Undo", keys: "Ctrl+Z" },
      { label: "Open shortcuts dialog", keys: "Ctrl+/" },
      { label: "Jump to main panel", keys: "Ctrl+Alt+," },
    ],
  },
];
