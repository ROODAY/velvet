import { useState } from "react";
import { Box, Divider, IconButton, ListItemIcon, ListItemText, Menu, MenuItem, Typography } from "@mui/material";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { SortMode } from "../core/generated/SortMode";
import { Icon } from "../app/Icon";
import { listId } from "../lib/listKey";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { ListNameDialog } from "../dialogs/ListNameDialog";
import { useEngine } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { useHideUndo, useSnack } from "../tasks/Snackbar";

const SORTS: [SortMode, string][] = [
  ["MyOrder", "My order"],
  ["Date", "Date"],
  ["Deadline", "Deadline"],
  ["Priority", "Priority"],
  ["StarredRecently", "Starred recently"],
  ["Title", "Title"],
];

/** Lists deleted from this tab's menus (by `listId`), so that a list's page tells them from lists gone on another device. */
const deletedHere = new Set<string>();

/** Whether the list was deleted from a menu here (then forgotten: a list of that name made later is another). */
export function takeDeletedHere(key: ListKey): boolean {
  return deletedHere.delete(listId(key));
}

/** Starred's ⋮ menu: only its sort. Not My order, as there is no order across lists; Starred can't be renamed or deleted. */
export function StarredMenu({ sort }: { sort: SortMode }) {
  const run = useRun();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const close = () => setAnchor(null);
  return (
    <>
      <IconButton aria-label="List options" aria-haspopup="menu" onClick={(e) => setAnchor(e.currentTarget)}>
        <Icon name="more_vert" />
      </IconButton>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={close} slotProps={{ list: { dense: true }, paper: { sx: { minWidth: 255 } } }}>
        <Typography sx={{ px: 2, py: 0.5, fontSize: 12, color: "text.secondary" }}>Sort by</Typography>
        {STARRED_SORTS.map(([mode, label]) => (
          <MenuItem
            key={mode}
            role="menuitemradio"
            aria-checked={sort === mode}
            onClick={() => {
              close();
              if (sort !== mode) void run({ SetStarredSort: { sort: mode } });
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }}>{sort === mode && <Icon name="check" size={18} />}</ListItemIcon>
            {label}
          </MenuItem>
        ))}
      </Menu>
    </>
  );
}

const STARRED_SORTS: [SortMode, string][] = [
  ["StarredRecently", "Starred recently"],
  ["Date", "Date"],
  ["Deadline", "Deadline"],
  ["Priority", "Priority"],
  ["Title", "Title"],
];

type Props = {
  list: ListSummary;
  /** Position among all lists; the first list has no "Move list to first position". */
  index: number;
  completedCount: number;
  onPrint(): void;
  /** The list was renamed here (its page follows the new name). */
  onRenamed?(name: string): void;
};

/** The ⋮ menu in a list card's header. */
export function ListMenu({ list, index, completedCount, onPrint, onRenamed }: Props) {
  const engine = useEngine();
  const run = useRun();
  const snack = useSnack();
  const hideUndo = useHideUndo();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const close = () => setAnchor(null);
  const isDefault = list.key === "MyTasks";

  const rename = async (name: string) => {
    if (!engine) throw new Error("Engine not ready");
    hideUndo();
    await engine.call({ op: "exec", command: { RenameList: { list: list.key, name } } });
    onRenamed?.(name);
    hideUndo(); // again: the command before this one may have answered, and shown its button, since
    setRenaming(false);
  };

  return (
    <>
      <IconButton aria-label="List options" aria-haspopup="menu" onClick={(e) => setAnchor(e.currentTarget)}>
        <Icon name="more_vert" />
      </IconButton>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={close} slotProps={{ list: { dense: true }, paper: { sx: { minWidth: 255 } } }}>
        <Typography sx={{ px: 2, py: 0.5, fontSize: 12, color: "text.secondary" }}>Sort by</Typography>
        {SORTS.map(([mode, label]) => (
          <MenuItem
            key={mode}
            role="menuitemradio"
            aria-checked={list.sort === mode}
            onClick={() => {
              close();
              if (list.sort !== mode) void run({ SetListSort: { list: list.key, sort: mode } });
            }}
          >
            <ListItemIcon sx={{ minWidth: 32 }}>{list.sort === mode && <Icon name="check" size={18} />}</ListItemIcon>
            {label}
          </MenuItem>
        ))}
        <Divider />
        <MenuItem
          onClick={() => {
            close();
            setRenaming(true);
          }}
        >
          Rename list
        </MenuItem>
        <MenuItem
          disabled={isDefault}
          onClick={() => {
            close();
            setDeleting(true);
          }}
        >
          <ListItemText primary="Delete list" secondary={isDefault ? "Default list can't be deleted" : undefined} />
        </MenuItem>
        {index > 0 && (
          <MenuItem
            onClick={() => {
              close();
              void run({ MoveList: { list: list.key, to_index: 0 } });
            }}
          >
            Move list to first position
          </MenuItem>
        )}
        <Divider />
        <MenuItem
          onClick={() => {
            close();
            onPrint();
          }}
        >
          Print list
        </MenuItem>
        <MenuItem
          disabled={completedCount === 0}
          onClick={() => {
            close();
            void run({ DeleteCompleted: { list: list.key } }).then((out) => {
              if (out !== undefined) snack("Completed tasks deleted", { undo: true });
            });
          }}
        >
          Delete all completed tasks
        </MenuItem>
      </Menu>
      {/* Dialogs render in portals but React bubbles their events: keep them out of the card. */}
      <Box component="span" onClick={(e) => e.stopPropagation()} sx={{ display: "contents" }}>
        <ListNameDialog open={renaming} title="Rename list" initialName={list.name} onSubmit={rename} onClose={() => setRenaming(false)} />
        <ConfirmDialog
          open={deleting}
          title="Delete this list?"
          message="All tasks in this list will be permanently deleted"
          confirmLabel="Delete"
          onClose={() => setDeleting(false)}
          onConfirm={() => {
            setDeleting(false);
            deletedHere.add(listId(list.key));
            void run({ DeleteList: { list: list.key } });
          }}
        />
      </Box>
    </>
  );
}
