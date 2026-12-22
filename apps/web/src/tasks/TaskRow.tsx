import { memo, useRef, type KeyboardEvent, type MouseEvent } from "react";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { TaskItem } from "../core/generated/TaskItem";
import { Icon } from "../app/Icon";
import { neighbourRow, requestFocus, successorRow, useRestoreFocus } from "../keyboard/focus";
import { completedLabel, nextLabel, todayYmd } from "../lib/dateLabels";
import type { ListName } from "../lib/listKey";
import type { MoveAction } from "../lib/moves";
import { MOTION } from "../lib/motion";
import { TaskMenu } from "../menus/TaskMenu";
import { useHold } from "../motion/HeldProvider";
import { useEngine, viewsLoaded } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { DateChip, DeadlineChip, NextChip } from "./DateChip";
import { PriorityChip } from "./PriorityChip";
import { hasLine } from "./rowHeight";
import { useSnack } from "./Snackbar";
import { TagChip } from "./TagChip";
import "./TaskRow.css";

type Props = {
  item: TaskItem;
  depth: 0 | 1;
  /** Today's date (YYYY-MM-DD) in `tz`. Only here so that the row is drawn again, with new date labels, when the day changes. */
  today: string;
  tz: string;
  /** Open subtasks that completing this task completes too (for the "N tasks completed" message). */
  subtaskCount?: number;
  /** Open rows only: the lists the task can move to. */
  lists?: ListName[];
  /** Whether "Move to top" applies (see `TaskMenu`). */
  canMoveTop?: boolean;
  /** Whether this is the board's roving tab stop. */
  tabStop?: boolean;
  /** Open rows only. */
  actions?: RowActions;
  /**
   * A copy of a task just completed here, kept in its place for a moment (`withHeld`): drawn as the open row with its
   * circle checked, and it takes no clicks, keys or focus and is hidden from screen readers.
   */
  held?: boolean;
  /** Small text above the title, on rows away from their list (search, the agenda): the list, or a subtask's parent. */
  context?: string | null;
  /** The agenda's row for the task's deadline: "Deadline" before the title, and no date chip (the date has its own row). */
  deadlineRow?: boolean;
};

/** What a card does for its rows, each called with the row's task id. One object for all of them, the same on every draw. */
export type RowActions = {
  edit(id: string): void;
  /** Absent where subtasks can't be added (search, the agenda): the task menu leaves the item out. */
  addSubtask?(id: string): void;
  /** The row took focus. */
  focused(id: string): void;
  /** Keyboard moves; absent where order means nothing (the Starred card). */
  move?(id: string, action: MoveAction): void;
};

const PRIORITY_KEYS: Record<string, string | null> = { 1: "H", 2: "M", 3: "L", 0: null };

const stop = (e: MouseEvent) => e.stopPropagation();

/** The held copy's check growing into its circle (keyframes in TaskRow.css). */
const CHECK_IN = "velvet-check-in";

/** One task. Memoised: only the rows a change touches are drawn again, so every prop must keep its identity between draws. */
export const TaskRow = memo(function TaskRow({ item, depth, tz, subtaskCount = 0, lists, canMoveTop = false, tabStop = false, actions, held = false, context = null, deadlineRow = false }: Props) {
  const engine = useEngine();
  const run = useRun();
  const snack = useSnack();
  const { hold, release } = useHold();
  const box = useRef<HTMLElement | null>(null);
  // On a list's card `SortableRow` does this too, for rows that move without being drawn again.
  useRestoreFocus(item.id, () => box.current);
  const now = new Date();
  // A held copy keeps the open row's look (and height), only its circle is checked.
  const done = item.completed && !held;

  // Until the row shows what the last click did: a second one of a double click would send the command again, which does
  // nothing but put up an Undo that has nothing to undo.
  const toggling = useRef(false);
  const toggleDone = async () => {
    if (toggling.current) return;
    toggling.current = true;
    try {
      await sendDone();
    } finally {
      await viewsLoaded();
      toggling.current = false;
    }
  };

  const sendDone = async () => {
    if (item.completed) {
      if ((await run({ Uncomplete: { id: item.id } })) !== undefined) snack("Task marked uncompleted", { undo: true });
      return;
    }
    // The row stays in its place for a moment from the click; its next occurrence, if it repeats, waits for it.
    hold(item, null);
    const out = await run<CommandOutput>({ Complete: { id: item.id } });
    if (out === undefined) return release(item.id);
    const successor = typeof out === "object" && "Successor" in out ? out.Successor : null;
    if (successor !== null) hold(item, successor);
    // Only for the message: without it, the task is completed all the same.
    const next = successor === null ? null : await engine?.call<TaskItem | null>({ op: "task", taskId: successor }).catch(() => null);
    if (next?.when) snack(`Task completed. ${nextLabel(next.when, new Date(), tz)}`, { undo: true });
    else if (subtaskCount > 0) snack(`${1 + subtaskCount} tasks completed`, { undo: true });
    else snack("Task completed", { undo: true });
  };

  const setStar = (starred: boolean) => void run({ UpdateTask: { id: item.id, patch: { starred } } });
  const toggleStar = () => setStar(!item.starred);

  const setPriority = (priority: string | null) => {
    if (priority !== item.priority) void run({ UpdateTask: { id: item.id, patch: { priority } } });
  };

  const remove = async () => {
    if ((await run({ DeleteTask: { id: item.id } })) !== undefined) snack("Task deleted", { undo: true });
  };

  /** Task shortcuts, when the row itself (not a button or field inside it) has focus. */
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (item.completed || !actions || e.target !== e.currentTarget || e.nativeEvent.isComposing) return;
    const row = e.currentTarget;
    const act = (fn: () => void) => {
      e.preventDefault();
      fn();
    };
    if (e.ctrlKey || e.metaKey) {
      if (e.altKey) return;
      if (e.key === "ArrowUp") act(() => actions.move?.(item.id, e.shiftKey ? "top" : "up"));
      else if (e.key === "ArrowDown") act(() => actions.move?.(item.id, e.shiftKey ? "bottom" : "down"));
      else if (e.key === "]") act(() => actions.move?.(item.id, "indent"));
      else if (e.key === "[") act(() => actions.move?.(item.id, "unindent"));
      return;
    }
    if (e.altKey) return;
    switch (e.key) {
      case "ArrowUp":
        return act(() => neighbourRow(row, "prev").focus());
      case "ArrowDown":
        return act(() => neighbourRow(row, "next").focus());
      case "Home":
        return act(() => neighbourRow(row, "first").focus());
      case "End":
        return act(() => neighbourRow(row, "last").focus());
      case "ArrowLeft":
        return act(() => row.closest("[data-testid=list-card]")?.querySelector<HTMLElement>("[data-card-header]")?.focus());
      case " ":
        return act(() => {
          successorRow(row)?.focus();
          void toggleDone();
        });
      case "Enter":
        return act(() => actions.edit(item.id));
      case "Backspace":
      case "Delete":
        return act(() => {
          successorRow(row)?.focus();
          void remove();
        });
      case "s":
      case "S":
        return act(toggleStar);
      case "+":
      case "=":
        return act(() => setStar(true));
      case "-":
        return act(() => setStar(false));
      case "1":
      case "2":
      case "3":
      case "0":
        return act(() => {
          requestFocus(item.id, successorRow(row)); // sorted by priority the row moves, filtered by it (search) it can go
          setPriority(PRIORITY_KEYS[e.key] ?? null);
        });
      case ".":
      case "v":
      case "V":
        return act(() => row.querySelector<HTMLElement>("[aria-label='Task options']")?.click());
    }
  };

  const completedAt = item.completed_at ? Date.parse(item.completed_at) : NaN;

  return (
    <Box
      ref={box}
      role="listitem"
      data-testid="task-row"
      data-depth={depth}
      data-task-id={item.id}
      data-flip-id={item.id}
      data-focus-row={!item.completed && actions ? "" : undefined}
      tabIndex={item.completed ? undefined : actions && !tabStop ? -1 : 0}
      aria-hidden={held || undefined}
      inert={held}
      onFocus={(e) => {
        if (e.target === e.currentTarget) actions?.focused(item.id);
      }}
      onClick={item.completed ? undefined : () => actions?.edit(item.id)}
      onKeyDown={onKeyDown}
      sx={{
        display: "flex",
        alignItems: "flex-start",
        gap: 1.5,
        pl: 2 + (depth === 1 ? 4.5 : 0),
        pr: 1,
        py: 0.75,
        cursor: done ? "default" : "pointer",
        outline: "none",
        "&:hover, &:focus-visible": { bgcolor: "action.hover" },
        "&:focus-visible": { outline: "2px solid", outlineColor: "primary.main", outlineOffset: -2 },
        "&:hover .row-hover, &:focus-within .row-hover": { opacity: 1 },
      }}
      // A held copy's look is inline rather than in style rules of its own: a rule added when the first copy is drawn
      // makes the browser restyle the whole page (25 ms on 2,000 rows), and more rules shared by every row make every
      // row slower to draw.
      style={held ? { pointerEvents: "none" } : undefined}
    >
      <ButtonBase
        aria-label={done ? "Mark incomplete" : "Mark complete"}
        onClick={(e) => {
          stop(e);
          void toggleDone();
        }}
        sx={{
          width: 20,
          height: 20,
          mt: 0.25,
          flexShrink: 0,
          borderRadius: "50%",
          boxSizing: "border-box",
          border: done ? "none" : "2px solid",
          borderColor: "text.secondary",
          color: "primary.main",
          "&:hover .check": { opacity: 1 },
        }}
        style={held ? { border: "none" } : undefined}
      >
        {held ? (
          <span style={{ display: "flex", animation: `${CHECK_IN} ${MOTION.check}ms ${MOTION.ease}` }}>
            <Icon name="check" size={20} />
          </span>
        ) : done ? <Icon name="check" size={20} /> : <Box className="check" sx={{ opacity: 0, display: "flex", color: "text.secondary" }}><Icon name="check" size={14} /></Box>}
      </ButtonBase>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        {context && (
          <Typography data-testid="task-context" sx={{ fontSize: 12, lineHeight: "16px", color: "text.secondary", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {context}
          </Typography>
        )}
        <Typography
          data-testid={deadlineRow ? undefined : "task-title"}
          sx={{ fontSize: 14, lineHeight: "20px", overflowWrap: "anywhere", color: done ? "text.secondary" : "text.primary" }}
        >
          {deadlineRow ? (
            <>
              {/* Red once the deadline has passed, as its chip is (the core's `overdue` is about the date only). */}
              <Box component="span" data-testid="deadline-label" sx={{ fontWeight: 500, mr: 0.75, color: item.deadline !== null && item.deadline < todayYmd(now, tz) ? "error.main" : "text.secondary" }}>
                Deadline
              </Box>
              <span data-testid="task-title">{item.title}</span>
            </>
          ) : (
            item.title
          )}
        </Typography>
        {item.details && (
          <Typography sx={{ fontSize: 12, color: "text.secondary", overflowWrap: "anywhere", display: "-webkit-box", WebkitLineClamp: 2, WebkitBoxOrient: "vertical", overflow: "hidden" }}>
            {item.details}
          </Typography>
        )}
        {done && !Number.isNaN(completedAt) && (
          <Typography data-testid="completed-label" sx={{ fontSize: 12, color: "text.secondary" }}>
            {completedLabel(completedAt, tz)}
          </Typography>
        )}
        {(done ? item.next !== null : hasLine(item)) && (
          // The colours are what the priority and tag chips take.
          <Box data-testid="task-line" sx={{ display: "flex", flexWrap: "wrap", gap: 0.75, mt: 0.5, color: "text.secondary", borderColor: "divider" }}>
            {!done && item.priority !== null && <PriorityChip priority={item.priority} />}
            {!done && item.when && !deadlineRow && <DateChip when={item.when} overdue={item.overdue} repeating={item.repeat !== null} nagging={item.nag !== null} now={now} tz={tz} />}
            {!done && item.deadline && <DeadlineChip deadline={item.deadline} now={now} tz={tz} />}
            {!done && item.tags.map((t) => <TagChip key={t} tag={t} />)}
            {done && item.next && <NextChip next={item.next} now={now} tz={tz} />}
          </Box>
        )}
      </Box>
      {done ? (
        <IconButton size="small" className="row-hover" aria-label="Delete task" onClick={(e) => { stop(e); void remove(); }} sx={{ opacity: 0, color: "text.secondary" }}>
          <Icon name="delete" size={20} />
        </IconButton>
      ) : (
        <>
          {actions && lists && (
            <TaskMenu item={item} isSubtask={depth === 1 || item.parent !== null} canMoveTop={canMoveTop} lists={lists} now={now} tz={tz} onAddSubtask={actions.addSubtask && (() => actions.addSubtask?.(item.id))} onPriority={setPriority} onDelete={() => void remove()} />
          )}
        <IconButton
          size="small"
          className={item.starred ? undefined : "row-hover"}
          aria-label="Star task"
          aria-pressed={item.starred}
          onClick={(e) => {
            stop(e);
            toggleStar();
          }}
          sx={{ opacity: item.starred ? 1 : 0, color: item.starred ? "primary.main" : "text.secondary" }}
        >
          <Icon name="star" fill={item.starred} size={20} />
        </IconButton>
        </>
      )}
    </Box>
  );
});
