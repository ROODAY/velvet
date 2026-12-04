import { useRef, type KeyboardEvent, type MouseEvent } from "react";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ListSummary } from "../core/generated/ListSummary";
import type { TaskItem } from "../core/generated/TaskItem";
import { Icon } from "../app/Icon";
import { neighbourRow, successorRow, useRestoreFocus } from "../keyboard/focus";
import { completedLabel, localTz } from "../lib/dateLabels";
import type { MoveAction } from "../lib/moves";
import { TaskMenu } from "../menus/TaskMenu";
import { useRun } from "../state/useRun";
import { DateChip, DeadlineChip, NextChip } from "./DateChip";
import { useSnack } from "./Snackbar";

type Props = {
  item: TaskItem;
  depth: 0 | 1;
  onEdit(): void;
  /** Open subtasks shown under this row (for the "N tasks completed" message). */
  subtaskCount?: number;
  /** Open rows only: the lists the task can move to, whether it is first among its siblings, and how to start a subtask. */
  menu?: {
    lists: ListSummary[];
    isFirst: boolean;
    onAddSubtask(): void;
    /** Whether this is the board's roving tab stop, and the report that it took focus. */
    tabStop: boolean;
    onFocused(): void;
    /** Keyboard moves; absent where order means nothing (the Starred card). */
    onMove?(action: MoveAction): void;
  };
};

const stop = (e: MouseEvent) => e.stopPropagation();

export function TaskRow({ item, depth, onEdit, subtaskCount = 0, menu }: Props) {
  const run = useRun();
  const snack = useSnack();
  const now = new Date();
  const tz = localTz();
  const done = item.completed;

  const toggleDone = async () => {
    if (done) {
      if ((await run({ Uncomplete: { id: item.id } })) !== undefined) snack("Task marked uncompleted", { undo: true });
      return;
    }
    const out = await run<CommandOutput>({ Complete: { id: item.id } });
    if (out === undefined) return;
    const successor = typeof out === "object" && "Successor" in out ? out.Successor : null;
    if (item.repeat && successor !== null) snack("Task completed and will reappear on its next scheduled day", { undo: true });
    else if (subtaskCount > 0) snack(`${1 + subtaskCount} tasks completed`, { undo: true });
    else snack("Task completed", { undo: true });
  };

  const setStar = (starred: boolean) => void run({ UpdateTask: { id: item.id, patch: { starred } } });
  const toggleStar = () => setStar(!item.starred);

  const remove = async () => {
    if ((await run({ DeleteTask: { id: item.id } })) !== undefined) snack("Task deleted", { undo: true });
  };

  const el = useRef<HTMLDivElement>(null);
  useRestoreFocus(item.id, el);

  /** Task shortcuts, when the row itself (not a button or field inside it) has focus. */
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (done || !menu || e.target !== e.currentTarget || e.nativeEvent.isComposing) return;
    const row = e.currentTarget;
    const act = (fn: () => void) => {
      e.preventDefault();
      fn();
    };
    if (e.ctrlKey || e.metaKey) {
      if (e.altKey) return;
      if (e.key === "ArrowUp") act(() => menu.onMove?.(e.shiftKey ? "top" : "up"));
      else if (e.key === "ArrowDown") act(() => menu.onMove?.(e.shiftKey ? "bottom" : "down"));
      else if (e.key === "]") act(() => menu.onMove?.("indent"));
      else if (e.key === "[") act(() => menu.onMove?.("unindent"));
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
        return act(onEdit);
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
      case ".":
      case "v":
      case "V":
        return act(() => row.querySelector<HTMLElement>("[aria-label='Task options']")?.click());
    }
  };

  const completedAt = item.completed_at ? Date.parse(item.completed_at) : NaN;

  return (
    <Box
      role="listitem"
      data-testid="task-row"
      data-depth={depth}
      ref={el}
      data-task-id={item.id}
      data-focus-row={!done && menu ? "" : undefined}
      tabIndex={done ? undefined : menu && !menu.tabStop ? -1 : 0}
      onFocus={(e) => {
        if (e.target === e.currentTarget) menu?.onFocused();
      }}
      onClick={done ? undefined : onEdit}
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
      >
        {done ? <Icon name="check" size={20} /> : <Box className="check" sx={{ opacity: 0, display: "flex", color: "text.secondary" }}><Icon name="check" size={14} /></Box>}
      </ButtonBase>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography
          data-testid="task-title"
          sx={{ fontSize: 14, lineHeight: "20px", overflowWrap: "anywhere", textDecoration: done ? "line-through" : "none", color: done ? "text.secondary" : "text.primary" }}
        >
          {item.title}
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
        {((!done && (item.when || item.deadline)) || (done && item.next)) && (
          <Box sx={{ display: "flex", flexWrap: "wrap", gap: 0.75, mt: 0.5 }}>
            {!done && item.when && <DateChip when={item.when} repeating={item.repeat !== null} now={now} tz={tz} />}
            {!done && item.deadline && <DeadlineChip deadline={item.deadline} now={now} tz={tz} />}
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
          {menu && (
            <TaskMenu item={item} isSubtask={depth === 1} isFirst={menu.isFirst} lists={menu.lists} now={now} tz={tz} onAddSubtask={menu.onAddSubtask} onDelete={() => void remove()} />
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
}
