import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Box, Typography } from "@mui/material";
import type { Heading } from "../core/generated/Heading";
import type { TaskItem } from "../core/generated/TaskItem";
import { focusSidebar } from "../keyboard/focus";
import type { ListName } from "../lib/listKey";
import { viewsLoaded } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { DateHeading } from "./DateHeading";
import { editPatch } from "./editPatch";
import { TaskEditor, type EditorValues } from "./TaskEditor";
import { type RowActions, TaskRow } from "./TaskRow";
import { rowHeight } from "./rowHeight";
import { type Entry, VirtualRows } from "./VirtualRows";

/**
 * A row of a flat card. `key` is the row's own: a task can show twice (the agenda's date and deadline rows).
 * `group`: a list's name and how many of its tasks follow (search); `day`: a date heading (the agenda); `note`: a line of
 * text, such as "Nothing today".
 */
export type FlatEntry = Entry &
  (
    | { kind: "group"; name: string; count: number }
    | { kind: "day"; heading: Heading }
    | { kind: "note"; text: string }
    | { kind: "row"; item: TaskItem; context: string | null; deadlineRow?: boolean }
  );

export const flatRow = (key: string, item: TaskItem, context: string | null, deadlineRow = false): FlatEntry => ({ key, estimate: rowHeight(item) + (context ? 16 : 0), kind: "row", item, context, deadlineRow });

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
};

/**
 * One wide card of rows from several lists, in an order the card doesn't own (search's results, the agenda): rows
 * complete, star and open their editor as in a list, but nothing is added or dragged here.
 */
export function FlatCard({ title, entries, lists, today, tz, footer }: Props) {
  const run = useRun();
  const card = useRef<HTMLElement | null>(null);
  // The row being edited, by its key.
  const [editing, setEditing] = useState<string | null>(null);
  const [roving, setRoving] = useState<string | null>(null);
  const now = new Date();

  const rows = useMemo(() => entries.flatMap((e) => (e.kind === "row" ? [e] : [])), [entries]);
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
    if (Object.keys(patch).length > 0 && (await run({ UpdateTask: { id: item.id, patch } })) === undefined) return false;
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
          return <TaskEditor initial={item} isSubtask={item.parent !== null} now={now} tz={tz} onSave={(v, _how, base) => save(e.key, item, v, base)} onCancel={() => close(e.key)} />;
        return (
          <Box data-row-key={e.key} onPointerDownCapture={() => (clicked.current = e.key)}>
            <TaskRow item={item} depth={0} today={today} tz={tz} lists={lists} tabStop={e.key === tabStopKey} actions={actions} context={e.context} deadlineRow={e.deadlineRow} />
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
      <VirtualRows label={title} entries={entries} keep={keep} render={render} />
      {footer}
    </Box>
  );
}
