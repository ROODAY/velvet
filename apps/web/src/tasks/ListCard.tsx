import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { useDroppable } from "@dnd-kit/core";
import { SortableContext, useSortable, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { Command } from "../core/generated/Command";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { Icon } from "../app/Icon";
import { useDragState } from "../dnd/DragState";
import { SortableRow } from "../dnd/SortableRow";
import { focusSidebar, requestFocus, useRestoreFocus } from "../keyboard/focus";
import { type ListName, listId } from "../lib/listKey";
import { keyMove } from "../lib/moves";
import { ListMenu } from "../menus/ListMenu";
import { clearOpenRequest, useOpenRequest, type OpenRequest } from "../reminders/openTask";
import "../print.css";
import { viewsLoaded } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { CompletedSection } from "./CompletedSection";
import { EmptyState } from "./EmptyState";
import { TaskEditor, type EditorValues, type SaveHow } from "./TaskEditor";
import { type RowActions, TaskRow } from "./TaskRow";

/** `parent` is set when adding a subtask under that task. */
type NewEditor = { kind: "new"; key: number; parent: string | null; /** The list chosen on the Starred card. */ list?: ListKey };
type Editing = NewEditor | { kind: "edit"; id: string } | null;

type Props = {
  title: string;
  addLabel: string;
  /** Where new tasks go. */
  list: ListKey;
  open: TaskNode[];
  completed: TaskItem[];
  /** The Starred card: new tasks are starred, and its empty state says so. */
  starred?: boolean;
  /** Every list, in order (for moving tasks between lists). */
  lists: ListName[];
  /** Today's date (YYYY-MM-DD) in `tz`: a new day draws the date labels again. */
  today: string;
  tz: string;
  /** This card's list, for its menu; absent on the Starred card, which has no list menu. */
  summary?: ListSummary;
  /** Keyboard list moves, decided by the board (it knows which cards are shown). */
  onMoveList?(key: ListKey, action: ListMove): void;
};

export type ListMove = "up" | "down" | "top" | "bottom";

/**
 * One list's card: the frame, which drag and drop draws again whenever anything on the board is added or dragged, around
 * the memoised content. Memoised itself, so every prop must keep its identity between draws.
 */
export const ListCard = memo(function ListCard(props: Props) {
  const { title, list, starred = false, summary } = props;
  const drag = useDragState();
  const cid = starred ? "starred" : listId(list);
  const card = useRef<HTMLElement | null>(null);
  useRestoreFocus(`card:${cid}`, () => card.current?.querySelector<HTMLElement>("[data-card-header]") ?? null);

  const { setNodeRef: setSortRef, setActivatorNodeRef, listeners, transform, transition, isDragging, isOver: sortOver } = useSortable({ id: `card:${cid}`, disabled: !summary, data: { type: "card", card: cid, key: list } });
  const { setNodeRef: setDropRef, isOver: dropOver } = useDroppable({ id: `drop:${cid}`, disabled: !summary, data: { type: "cardDrop", card: cid } });
  const setCardRef = (el: HTMLElement | null) => {
    card.current = el;
    setSortRef(el);
    setDropRef(el);
  };
  const dropHint = drag.kind === "task" && drag.overCard === cid && drag.fromCard !== cid;

  return (
    <Box
      component="section"
      ref={setCardRef}
      aria-label={title}
      data-testid="list-card"
      data-drop-over={sortOver || dropOver ? "" : undefined}
      style={{ transform: CSS.Transform.toString(transform), transition: transition }}
      sx={(t) => ({
        position: "relative",
        zIndex: isDragging ? 3 : 0,
        // Google's card: shares the row's width between 300 and 680 px, all cards alike.
        flex: "1 1 680px",
        minWidth: 300,
        maxWidth: 680,
        mx: "4px",
        mb: "4px",
        bgcolor: t.custom.card,
        borderRadius: 3,
        pb: 1,
        overflow: "hidden",
        outline: dropHint ? "2px solid" : "none",
        outlineColor: "primary.main",
        boxShadow: isDragging ? t.shadows[8] : "none",
        "&:hover .card-handle": { opacity: 1 },
      })}
    >
      {summary && (
        <Box
          ref={setActivatorNodeRef}
          {...listeners}
          className="card-handle"
          data-testid="card-handle"
          title="Drag to reorder list"
          sx={{ position: "absolute", top: 0, left: "50%", ml: "-24px", width: 48, height: 16, display: "flex", alignItems: "center", justifyContent: "center", cursor: "grab", opacity: isDragging ? 1 : 0, color: "text.secondary", touchAction: "none" }}
        >
          <Icon name="drag_handle" size={18} />
        </Box>
      )}
      <CardContent {...props} cid={cid} card={card} />
    </Box>
  );
});

type ContentProps = Props & { cid: string; card: RefObject<HTMLElement | null> };

/** The card's header, tasks and editors. */
const CardContent = memo(function CardContent({ title, addLabel, list, open, completed, starred = false, lists, today, tz, summary, onMoveList, cid, card }: ContentProps) {
  const run = useRun();
  const [editing, setEditing] = useState<Editing>(null);
  // Editors left with Enter whose save isn't done, newest first. One whose save failed stays, with its text.
  const [left, setLeft] = useState<NewEditor[]>([]);
  const keySeq = useRef(1);
  const [roving, setRoving] = useState<string | null>(null);
  const drag = useDragState();
  const now = new Date();
  const myOrder = !starred && summary?.sort === "MyOrder";

  // A clicked reminder asks the card showing the task to open its editor (and scroll into view).
  const openRequest = useOpenRequest();
  const [handledRequest, setHandledRequest] = useState<OpenRequest | null>(null);
  const takesRequest = openRequest !== null && openRequest.list === cid && open.some((n) => n.task.id === openRequest.id || n.subtasks.some((x) => x.id === openRequest.id));
  if (takesRequest && openRequest !== handledRequest) {
    setHandledRequest(openRequest);
    setEditing({ kind: "edit", id: openRequest.id });
  }
  useEffect(() => {
    if (!openRequest || openRequest !== handledRequest) return;
    card.current?.querySelector("input[placeholder=Title]")?.scrollIntoView({ block: "nearest" });
    clearOpenRequest(openRequest);
  }, [openRequest, handledRequest, card]);

  const openNew = (parent: string | null) => setEditing({ kind: "new", key: keySeq.current++, parent });

  // A save that finishes after the user moved on to another editor must not close that one.
  const closeIf = (same: (e: NonNullable<Editing>) => boolean) => setEditing((cur) => (cur && same(cur) ? null : cur));
  /** Replaces the editor that was just saved with `next`, unless the user opened another meanwhile. */
  const replaceIf = (same: (e: NonNullable<Editing>) => boolean, next: Editing) => setEditing((cur) => (cur && same(cur) ? next : cur));

  const leave = (key: number) => setLeft((l) => l.filter((e) => e.key !== key));

  const saveNew = async (parent: string | null, key: number, v: EditorValues, how: SaveHow): Promise<boolean> => {
    if (how === "chain") {
      // The next editor opens now, not after the save (which waits for a sync in progress): typing goes on meanwhile.
      setLeft((l) => (l.some((e) => e.key === key) ? l : [{ kind: "new", key, parent }, ...l]));
      // The next task goes to the same list until another is chosen.
      if (editing?.kind === "new" && editing.key !== key) {
        // A failed one tried again while the next editor is already open.
        const titles = card.current?.querySelectorAll<HTMLElement>("textarea[placeholder=Title]") ?? [];
        [...titles].find((el) => el !== document.activeElement)?.focus();
      } else setEditing({ kind: "new", key: keySeq.current++, parent, list: v.list ?? undefined });
    }
    const out = await run<CommandOutput>({ AddTask: { list: v.list ?? list, parent, title: v.title, details: v.details, when: v.when, deadline: v.deadline, starred, repeat: v.repeat } });
    if (out === undefined) return false;
    await viewsLoaded(); // what was typed stays in view until the task's own row is there
    const created = typeof out === "object" && "Task" in out ? out.Task : null;
    const justSaved = (e: NonNullable<Editing>) => e.kind === "new" && e.key === key;
    leave(key);
    if (how === "subtask") {
      const next: Editing = { kind: "new", key: keySeq.current++, parent: parent === null && created !== null ? created : parent };
      setEditing((cur) => (cur === null || justSaved(cur) ? next : cur));
    } else if (how === "close") closeIf(justSaved);
    return true;
  };

  const saveEdit = async (item: TaskItem, v: EditorValues, base: EditorValues, how: SaveHow): Promise<boolean> => {
    // Only what the user changed since the editor opened; fields that changed elsewhere (sync) stay as they are.
    const patch: Extract<Command, { UpdateTask: unknown }>["UpdateTask"]["patch"] = {};
    if (v.title !== base.title) patch.title = v.title;
    if (v.details !== base.details) patch.details = v.details;
    if (JSON.stringify(v.when) !== JSON.stringify(base.when)) patch.when = v.when;
    if (v.deadline !== base.deadline) patch.deadline = v.deadline;
    if (JSON.stringify(v.repeat) !== JSON.stringify(base.repeat)) patch.repeat = v.repeat;
    if (Object.keys(patch).length > 0 && (await run({ UpdateTask: { id: item.id, patch } })) === undefined) return false;
    await viewsLoaded(); // closed sooner, the row would show the old values for a moment
    const justSaved = (e: NonNullable<Editing>) => e.kind === "edit" && e.id === item.id;
    if (how === "subtask" && item.parent === null) replaceIf(justSaved, { kind: "new", key: keySeq.current++, parent: item.id });
    else closeIf(justSaved);
    return true;
  };

  // Where a row can move depends on the rows around it: read when a key is pressed, so a change to them doesn't change `actions`.
  const openNow = useRef(open);
  useLayoutEffect(() => {
    openNow.current = open;
  }, [open]);
  const actions = useMemo<RowActions>(
    () => ({
      edit: (id) => setEditing({ kind: "edit", id }),
      addSubtask: (id) => setEditing({ kind: "new", key: keySeq.current++, parent: id }),
      focused: setRoving,
      move: starred
        ? undefined
        : (id, action) => {
            if (!myOrder) return; // like dragging, keyboard moves only apply in My order
            const to = keyMove(openNow.current, id, action);
            if (!to) return;
            requestFocus(id);
            void run({ MoveTask: { id, to } });
          },
    }),
    [starred, myOrder, run],
  );

  const onHeaderKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.target !== e.currentTarget || e.nativeEvent.isComposing) return;
    const mod = e.ctrlKey || e.metaKey;
    if (mod && !e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      requestFocus(`card:${cid}`);
      onMoveList?.(list, e.key === "ArrowUp" ? (e.shiftKey ? "top" : "up") : e.shiftKey ? "bottom" : "down");
    } else if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
      e.preventDefault();
      print();
    } else if (!mod && !e.altKey) {
      if (e.key === "Enter") {
        e.preventDefault();
        openNew(null);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        card.current?.querySelector<HTMLElement>("[data-focus-row]")?.focus();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        focusSidebar();
      } else if (e.key === "." || e.key.toLowerCase() === "v") {
        e.preventDefault();
        card.current?.querySelector<HTMLElement>("[aria-label='List options']")?.click();
      }
    }
  };

  /** Prints this card only: print.css shows just the card marked `data-printing`. */
  const print = () => {
    const el = card.current;
    if (!el) return;
    document.querySelectorAll("[data-printing]").forEach((n) => n.removeAttribute("data-printing"));
    el.setAttribute("data-printing", "");
    window.addEventListener("afterprint", () => el.removeAttribute("data-printing"), { once: true });
    window.print();
  };

  // The row that is the tab stop: the last one focused, else the first.
  const ids = open.flatMap((n) => [n.task.id, ...n.subtasks.map((x) => x.id)]);
  const tabStopId = roving !== null && ids.includes(roving) ? roving : ids[0];
  // While a task is dragged its subtasks travel with it: they are hidden and not part of the sort.
  const dragged = drag.kind === "task" ? drag.activeId : null;
  const shown = (node: TaskNode) => (node.task.id === dragged ? [] : node.subtasks);
  const sortIds = open.flatMap((n) => [n.task.id, ...shown(n).map((x) => x.id)]).filter((id) => !(editing?.kind === "edit" && editing.id === id));

  const renderTask = (item: TaskItem, depth: 0 | 1, subtaskCount: number, isFirst: boolean) => {
    if (editing?.kind === "edit" && editing.id === item.id)
      return <TaskEditor key={`edit-${item.id}`} initial={item} isSubtask={depth === 1} hasSubtasks={subtaskCount > 0 || completed.some((c) => c.parent === item.id)} now={now} tz={tz} onSave={(v, how, base) => saveEdit(item, v, base, how)} onCancel={() => setEditing(null)} />;
    const row = (
      <TaskRow
        key={item.id}
        item={item}
        depth={depth}
        today={today}
        tz={tz}
        subtaskCount={subtaskCount}
        lists={lists}
        // Google hides "Move to top" under any sort but My order (the keyboard path guards with `myOrder` too).
        canMoveTop={myOrder && !isFirst}
        tabStop={item.id === tabStopId}
        actions={actions}
      />
    );
    return starred ? (
      row
    ) : (
      <SortableRow key={item.id} id={item.id} card={cid} depth={depth} draggable={myOrder}>
        {row}
      </SortableRow>
    );
  };

  // One keyed list, so an editor keeps its state (what was typed) when it moves from `editing` to `left`.
  const newEditors = (parent: string | null) =>
    [...(editing?.kind === "new" ? [editing] : []), ...left]
      .filter((e) => e.parent === parent)
      .map(({ key, list: chosen }) => (
        <TaskEditor
          key={`new-${key}`}
          isSubtask={parent !== null}
          pick={starred && parent === null ? { lists, first: chosen ?? list } : undefined}
          now={now}
          tz={tz}
          onSave={(v, how) => saveNew(parent, key, v, how)}
          onCancel={() => {
            leave(key);
            closeIf((e) => e.kind === "new" && e.key === key);
          }}
        />
      ));

  const empty = open.length === 0 ? (completed.length > 0 ? "done" : starred ? "starred" : "empty") : null;

  return (
    <>
      <Box
        data-card-header
        tabIndex={0}
        onKeyDown={onHeaderKey}
        sx={{ display: "flex", alignItems: "center", pl: 2, pr: 0.5, height: 52, outline: "none", "&:focus-visible": { outline: "2px solid", outlineColor: "primary.main", outlineOffset: -2 } }}
      >
        <Typography component="h2" data-testid="card-title" sx={{ flex: 1, fontSize: 16, minWidth: 0, overflowWrap: "anywhere" }}>
          {title}
        </Typography>
        {summary ? (
          <ListMenu list={summary} index={lists.findIndex((l) => listId(l.key) === listId(summary.key))} completedCount={completed.length} onPrint={print} />
        ) : (
          <IconButton aria-label="List options" disabled>
            <Icon name="more_vert" />
          </IconButton>
        )}
      </Box>
      <ButtonBase
        data-add-task
        onClick={() => openNew(null)}
        sx={{ mx: 1, px: 1.5, height: 40, gap: 1.5, borderRadius: 5, justifyContent: "flex-start", color: "primary.main", fontSize: 14, width: "calc(100% - 16px)", "&:hover": { bgcolor: "action.hover" } }}
      >
        <Icon name="add_task" size={20} />
        {addLabel}
      </ButtonBase>
      <SortableContext items={sortIds} strategy={verticalListSortingStrategy}>
        <Box role="list" aria-label={`${title}, ${open.length} ${open.length === 1 ? "task" : "tasks"}`}>
          {newEditors(null)}
          {open.map((node, i) => (
            <Box key={node.task.id}>
              {renderTask(node.task, 0, node.subtasks.length, i === 0)}
              {newEditors(node.task.id)}
              {shown(node).map((s, j) => renderTask(s, 1, 0, j === 0))}
            </Box>
          ))}
        </Box>
      </SortableContext>
      {empty && <EmptyState kind={empty} />}
      <CompletedSection items={completed} today={today} tz={tz} />
    </>
  );
});
