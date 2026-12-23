import { useState } from "react";
import { Box, Divider, IconButton, ListItemIcon, Menu, MenuItem, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ListKey } from "../core/generated/ListKey";
import type { TaskItem } from "../core/generated/TaskItem";
import { Icon } from "../app/Icon";
import { DeadlinePicker } from "../dialogs/DeadlinePicker";
import { ListNameDialog } from "../dialogs/ListNameDialog";
import { type ListName, listId } from "../lib/listKey";
import { topOf, unindentOf } from "../lib/moves";
import { PRIORITIES, isOwnPriority, priorityColour, priorityLabel } from "../lib/priority";
import { useEngine } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { useHideUndo, useSnack } from "../tasks/Snackbar";

type Props = {
  item: TaskItem;
  isSubtask: boolean;
  /** Whether "Move to top" applies: the list is in My order and the task is not already first. */
  canMoveTop: boolean;
  lists: ListName[];
  now: Date;
  tz: string;
  /** Absent where subtasks can't be added here (search, the agenda). */
  onAddSubtask?(): void;
  onPriority(priority: string | null): void;
  onDelete(): void;
};

const stop = (e: { stopPropagation(): void }) => e.stopPropagation();

/** The ⋮ menu of a task row. Items follow the task: no deadline or subtask for a repeating task, etc. */
export function TaskMenu({ item, isSubtask, canMoveTop, lists, now, tz, onAddSubtask, onPriority, onDelete }: Props) {
  const engine = useEngine();
  const run = useRun();
  const snack = useSnack();
  const hideUndo = useHideUndo();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [deadlineAt, setDeadlineAt] = useState<HTMLElement | null>(null);
  const [newList, setNewList] = useState(false);
  const repeating = item.repeat !== null;
  const priorities: (string | null)[] = [...PRIORITIES.map(([p]) => p), ...(item.priority !== null && isOwnPriority(item.priority) ? [item.priority] : []), null];
  const close = () => setAnchor(null);

  const moveTo = async (key: ListKey, name: string) => {
    const out = await run({ MoveTask: { id: item.id, to: { list: key, parent: null, after: null } } });
    if (out !== undefined) snack(`Task moved to ${name}`, { undo: true });
  };

  const createListAndMove = async (name: string) => {
    if (!engine) throw new Error("Engine not ready");
    hideUndo();
    const out = await engine.call<CommandOutput>({ op: "exec", command: { CreateList: { name } } });
    if (typeof out !== "object" || !("List" in out)) throw new Error("Unexpected reply from the engine");
    setNewList(false);
    await moveTo(out.List, name);
  };

  return (
    // Menus and dialogs render in portals but React still bubbles their events here: keep them away from the row.
    <Box component="span" onClick={stop} onKeyDown={stop} sx={{ display: "contents" }}>
      <IconButton
        size="small"
        className="row-hover"
        aria-label="Task options"
        aria-haspopup="menu"
        onClick={(e) => setAnchor(e.currentTarget)}
        sx={{ opacity: anchor ? 1 : 0, color: "text.secondary" }}
      >
        <Icon name="more_vert" size={20} />
      </IconButton>
      <Menu anchorEl={anchor} open={anchor !== null && deadlineAt === null} onClose={close} slotProps={{ list: { dense: true }, paper: { sx: { minWidth: 190 } } }}>
        {!repeating && (
          <MenuItem
            onClick={() => {
              setDeadlineAt(anchor);
              close();
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }}><Icon name="track_changes" size={20} /></ListItemIcon>
            Add deadline
          </MenuItem>
        )}
        {!isSubtask && !repeating && onAddSubtask && (
          <MenuItem
            onClick={() => {
              close();
              onAddSubtask();
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }}><Icon name="subdirectory_arrow_right" size={20} /></ListItemIcon>
            Add a subtask
          </MenuItem>
        )}
        {isSubtask && (
          <MenuItem
            onClick={() => {
              close();
              void run({ MoveTask: { id: item.id, to: unindentOf(item) } });
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }} />
            Unindent
          </MenuItem>
        )}
        {canMoveTop && (
          <MenuItem
            onClick={() => {
              close();
              void run({ MoveTask: { id: item.id, to: topOf(item) } });
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }}><Icon name="vertical_align_top" size={20} /></ListItemIcon>
            Move to top
          </MenuItem>
        )}
        <MenuItem
          onClick={() => {
            close();
            onDelete();
          }}
        >
          <ListItemIcon sx={{ minWidth: 32 }}><Icon name="delete" size={20} /></ListItemIcon>
          Delete
        </MenuItem>
        <Divider />
        <Typography sx={{ px: 2, py: 0.5, fontSize: 12, color: "text.secondary" }}>Priority</Typography>
        {priorities.map((p) => {
          const current = p === item.priority;
          return (
            <MenuItem
              key={JSON.stringify(p)}
              role="menuitemradio"
              aria-checked={current}
              onClick={() => {
                close();
                if (!current) onPriority(p);
              }}
            >
              <ListItemIcon sx={(t) => ({ minWidth: 32, color: priorityColour(t.custom.priority, p) })}>{p !== null && <Icon name="flag" fill={!isOwnPriority(p)} size={20} />}</ListItemIcon>
              <Box component="span" sx={{ flex: 1, mr: 2, maxWidth: 240, overflow: "hidden", textOverflow: "ellipsis" }}>{priorityLabel(p)}</Box>
              {current && <Icon name="check" size={20} />}
            </MenuItem>
          );
        })}
        <Divider />
        {lists.map((l) => {
          const current = listId(l.key) === listId(item.list);
          return (
            <MenuItem
              key={listId(l.key)}
              role="menuitemradio"
              aria-checked={current}
              onClick={() => {
                close();
                if (!current) void moveTo(l.key, l.name);
              }}
            >
              <ListItemIcon sx={{ minWidth: 32 }}>{current && <Icon name="check" size={20} />}</ListItemIcon>
              {l.name}
            </MenuItem>
          );
        })}
        <MenuItem
          onClick={() => {
            close();
            setNewList(true);
          }}
        >
          <ListItemIcon sx={{ minWidth: 32 }}>
            <Icon name="playlist_add" size={20} />
          </ListItemIcon>
          New list
        </MenuItem>
      </Menu>
      <DeadlinePicker
        anchorEl={deadlineAt}
        value={item.deadline}
        now={now}
        tz={tz}
        onClose={() => setDeadlineAt(null)}
        onDone={(ymd) => {
          setDeadlineAt(null);
          void run({ UpdateTask: { id: item.id, patch: { deadline: ymd } } });
        }}
      />
      <ListNameDialog open={newList} title="New list" onSubmit={createListAndMove} onClose={() => setNewList(false)} />
    </Box>
  );
}
