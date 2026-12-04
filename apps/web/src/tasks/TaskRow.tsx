import type { MouseEvent } from "react";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ListSummary } from "../core/generated/ListSummary";
import type { TaskItem } from "../core/generated/TaskItem";
import { Icon } from "../app/Icon";
import { completedLabel, localTz } from "../lib/dateLabels";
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
  menu?: { lists: ListSummary[]; isFirst: boolean; onAddSubtask(): void };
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

  const toggleStar = () => void run({ UpdateTask: { id: item.id, patch: { starred: !item.starred } } });

  const remove = async () => {
    if ((await run({ DeleteTask: { id: item.id } })) !== undefined) snack("Task deleted", { undo: true });
  };

  const completedAt = item.completed_at ? Date.parse(item.completed_at) : NaN;

  return (
    <Box
      role="listitem"
      data-testid="task-row"
      data-depth={depth}
      tabIndex={done ? undefined : 0}
      onClick={done ? undefined : onEdit}
      onKeyDown={(e) => {
        if (!done && e.target === e.currentTarget && e.key === "Enter") onEdit();
      }}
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
