import { useMemo, useState } from "react";
import { Box, ButtonBase } from "@mui/material";
import type { TaskItem } from "../core/generated/TaskItem";
import { Icon } from "../app/Icon";
import { rowHeight } from "./rowHeight";
import { TaskRow } from "./TaskRow";
import { VirtualRows } from "./VirtualRows";

/** "Completed (n)", collapsed by default; completed subtasks show flat. */
export function CompletedSection({ items, today, tz }: { items: TaskItem[]; today: string; tz: string }) {
  const [open, setOpen] = useState(false);
  const entries = useMemo(() => items.map((item) => ({ key: item.id, estimate: rowHeight(item), item })), [items]);
  if (items.length === 0) return null;
  return (
    <Box>
      <ButtonBase
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        sx={{ display: "flex", width: "100%", boxSizing: "border-box", justifyContent: "flex-start", gap: 1.5, pl: 2, pr: 1, height: 40, fontSize: 14, "&:hover": { bgcolor: "action.hover" } }}
      >
        <Icon name={open ? "arrow_drop_down" : "arrow_right"} size={20} />
        Completed ({items.length})
      </ButtonBase>
      {open && (
        <VirtualRows label="Completed tasks" entries={entries} render={(e) => <TaskRow item={e.item} depth={0} today={today} tz={tz} />} />
      )}
    </Box>
  );
}
