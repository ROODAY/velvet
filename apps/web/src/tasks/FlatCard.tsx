import { useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import { Box, Typography } from "@mui/material";
import type { TaskItem } from "../core/generated/TaskItem";
import { focusSidebar } from "../keyboard/focus";
import { isTaskGone } from "../lib/errorText";
import type { ListName } from "../lib/listKey";
import type { Held } from "../motion/held";
import { useHeldStore } from "../motion/HeldProvider";
import { viewsLoaded } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { DateHeading } from "./DateHeading";
import { editPatch } from "./editPatch";
import { TaskEditor, type EditorValues } from "./TaskEditor";
import { type RowActions, TaskRow } from "./TaskRow";
import { type FlatEntry, withEditedRow, withHeldRows } from "./flatEntry";
import { VirtualRows } from "./VirtualRows";

type Props = {
  title: string;
  entries: FlatEntry[];
  /** Every list, in order (for moving tasks between lists). */
  lists: ListName[];
  /** Today's date (YYYY-MM-DD) in `tz`: a new day draws the date labels again. */
  today: string;
  tz: string;
  /** Under the rows (search's "No tasks match"). */
  footer?: ReactNode;
  /** There is nothing to show, not even that there is nothing: no card, unless an editor is open in it. */
  blank?: boolean;
};

/**
 * One wide card of rows from several lists, in an order the card doesn't own (search's results, the agenda): rows
 * complete, star and open their editor as in a list, but nothing is added or dragged here.
 */
export function FlatCard({ title, entries, lists, today, tz, footer, blank = false }: Props) {
  const run = useRun();
  const card = useRef<HTMLElement | null>(null);
  // The row being edited, by its key.
  const [editing, setEditing] = useState<string | null>(null);
  const [roving, setRoving] = useState<string | null>(null);
  const now = new Date();

  const rows = useMemo(() => entries.flatMap((e) => (e.kind === "row" ? [e] : [])), [entries]);

  // The rows drawn: `entries` with the tasks just completed here kept in their places for a moment (`withHeldRows`), as a
  // list's card keeps them (`ListCard`), and the row being edited as long as it is (`withEditedRow`).
  // `entries` itself stays what the keyboard and the tab stop go by.
  const store = useHeldStore();
  const [merged, setMerged] = useState(() => ({ entries, held: store.get(), editing, shown: withHeldRows([], entries, store.get()) }));
  const prevIds = useMemo(() => new Set(merged.shown.flatMap((e) => (e.kind === "row" ? [e.item.id] : []))), [merged.shown]);
  const openIds = useMemo(() => new Set(rows.flatMap((r) => (r.item.completed ? [] : [r.item.id]))), [rows]);
  const selected = useRef<ReadonlyMap<string, Held>>(merged.held);
  const held = useSyncExternalStore(store.subscribe, () => (selected.current = store.select(prevIds, openIds, selected.current)));
  let shown = merged.shown;
  if (merged.entries !== entries || merged.held !== held || merged.editing !== editing) {
    shown = withEditedRow(merged.shown, withHeldRows(merged.shown, entries, held), editing);
    setMerged({ entries, held, editing, shown });
  }
  useLayoutEffect(() => store.seen(held, openIds), [store, held, openIds]);
  // The row last pressed on: a click doesn't always focus the row before `edit` (a click on its text does).
  const clicked = useRef<string | null>(null);
  // `edit` gets a task id; the row clicked (or with focus) is the one whose editor opens.
  const rowsNow = useRef(rows);
  useLayoutEffect(() => {
    rowsNow.current = rows;
  }, [rows]);
  const actions = useMemo<RowActions>(
    () => ({
      edit: (id) => {
        const focused = document.activeElement?.closest<HTMLElement>("[data-row-key]")?.dataset.rowKey;
        const own = rowsNow.current.filter((r) => r.item.id === id);
        setEditing(own.find((r) => r.key === focused)?.key ?? own.find((r) => r.key === clicked.current)?.key ?? own[0]?.key ?? null);
      },
      focused: setRoving,
    }),
    [],
  );
  // An editor left with the keyboard gives the focus back to its row.
  const focusRow = useRef<string | null>(null);
  useLayoutEffect(() => {
    const key = focusRow.current;
    focusRow.current = null;
    if (key === null || editing !== null || document.activeElement !== document.body) return;
    card.current?.querySelector<HTMLElement>(`[data-row-key="${CSS.escape(key)}"] [data-focus-row]`)?.focus();
  }, [editing]);

  const close = (key: string) => {
    if (document.activeElement?.closest("[data-testid=task-editor]")) focusRow.current = key;
    setEditing((cur) => (cur === key ? null : cur));
  };

  const save = async (key: string, item: TaskItem, v: EditorValues, base: EditorValues): Promise<boolean> => {
    const patch = editPatch(v, base);
    // Deleted meanwhile: the message says so, and there is nothing left to edit.
    let gone = false;
    if (Object.keys(patch).length > 0 && (await run({ UpdateTask: { id: item.id, patch } }, (e) => (gone = isTaskGone(e, item.id)))) === undefined && !gone) return false;
    await viewsLoaded();
    close(key);
    return true;
  };

  const ids = rows.flatMap((r) => (r.item.completed ? [] : [r.item.id]));
  const tabStop = roving !== null && ids.includes(roving) ? roving : ids[0];
  const tabStopKey = rows.find((r) => r.item.id === tabStop)?.key;
  const keep = [editing, tabStopKey].filter((k) => k != null);

  const render = (e: FlatEntry) => {
    switch (e.kind) {
      case "group":
        return (
          <Typography component="h3" data-testid="group-heading" sx={{ display: "flex", gap: 1, pl: 2, pr: 2, pt: 2, pb: 0.5, fontSize: 14, fontWeight: 500 }}>
            <Box component="span" sx={{ flex: 1, minWidth: 0, overflowWrap: "anywhere" }}>
              {e.name}
            </Box>
            <Box component="span" data-testid="group-count" sx={{ color: "text.secondary", fontWeight: 400 }}>
              {e.count}
            </Box>
          </Typography>
        );
      case "day":
        return <DateHeading heading={e.heading} now={now} tz={tz} />;
      case "note":
        return <Typography sx={{ pl: 2, py: 1, fontSize: 14, color: "text.secondary" }}>{e.text}</Typography>;
      case "row": {
        const { item } = e;
        if (editing === e.key)
          return <TaskEditor initial={item} isSubtask={item.parent !== null} hasSubtasks={e.hasSubtasks} now={now} tz={tz} onSave={(v, _how, base) => save(e.key, item, v, base)} onCancel={() => close(e.key)} />;
        return (
          <Box data-row-key={e.key} onPointerDownCapture={() => (clicked.current = e.key)}>
            <TaskRow item={item} depth={0} today={today} tz={tz} subtaskCount={e.openSubtasks} lists={lists} tabStop={e.key === tabStopKey} actions={actions} context={e.context} deadlineRow={e.deadlineRow} held={e.held} />
          </Box>
        );
      }
    }
  };

  const onHeaderKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.target !== e.currentTarget || e.nativeEvent.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "ArrowRight") {
      e.preventDefault();
      card.current?.querySelector<HTMLElement>("[data-focus-row]")?.focus();
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      focusSidebar();
    }
  };

  if (blank && editing === null) return null;
  return (
    <Box
      component="section"
      ref={card}
      aria-label={title}
      data-testid="list-card"
      sx={(t) => ({ position: "relative", flex: "1 1 680px", minWidth: 300, maxWidth: 680, mx: "4px", mb: "4px", bgcolor: t.custom.card, borderRadius: 3, pb: 1, overflow: "hidden" })}
    >
      <Box
        data-card-header
        tabIndex={0}
        onKeyDown={onHeaderKey}
        sx={{ display: "flex", alignItems: "center", pl: 2, pr: 0.5, height: 52, outline: "none", "&:focus-visible": { outline: "2px solid", outlineColor: "primary.main", outlineOffset: -2 } }}
      >
        <Typography component="h2" data-testid="card-title" sx={{ flex: 1, fontSize: 16, minWidth: 0, overflowWrap: "anywhere" }}>
          {title}
        </Typography>
      </Box>
      <VirtualRows label={title} entries={shown} keep={keep} render={render} />
      {footer}
    </Box>
  );
}
