import { useState } from "react";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { Command } from "../core/generated/Command";
import type { ListKey } from "../core/generated/ListKey";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { Icon } from "../app/Icon";
import { localTz } from "../lib/dateLabels";
import { useEngine } from "../state/EngineProvider";
import { CompletedSection } from "./CompletedSection";
import { EmptyState } from "./EmptyState";
import { useSnack } from "./Snackbar";
import { TaskEditor, type EditorValues } from "./TaskEditor";
import { TaskRow } from "./TaskRow";

type Editing = { kind: "new"; key: number } | { kind: "edit"; id: string } | null;

type Props = {
  title: string;
  addLabel: string;
  /** Where new tasks go. */
  list: ListKey;
  open: TaskNode[];
  completed: TaskItem[];
  /** The Starred card: new tasks are starred, and its empty state says so. */
  starred?: boolean;
};

export function ListCard({ title, addLabel, list, open, completed, starred = false }: Props) {
  const engine = useEngine();
  const snack = useSnack();
  const [editing, setEditing] = useState<Editing>(null);
  const [nextKey, setNextKey] = useState(1);
  const now = new Date();
  const tz = localTz();

  const send = (command: Command) => {
    engine?.call({ op: "exec", command }).catch((e: unknown) => snack(e instanceof Error ? e.message : String(e)));
  };

  const saveNew = (v: EditorValues, chain: boolean) => {
    send({ AddTask: { list, parent: null, title: v.title, details: v.details, when: v.when, deadline: v.deadline, starred, repeat: null } });
    if (chain) {
      setEditing({ kind: "new", key: nextKey });
      setNextKey(nextKey + 1);
    } else setEditing(null);
  };

  const saveEdit = (item: TaskItem, v: EditorValues) => {
    setEditing(null);
    const patch: Extract<Command, { UpdateTask: unknown }>["UpdateTask"]["patch"] = {};
    if (v.title !== item.title) patch.title = v.title;
    if (v.details !== item.details) patch.details = v.details;
    if (JSON.stringify(v.when) !== JSON.stringify(item.when)) patch.when = v.when;
    if (v.deadline !== item.deadline) patch.deadline = v.deadline;
    if (Object.keys(patch).length > 0) send({ UpdateTask: { id: item.id, patch } });
  };

  const renderTask = (item: TaskItem, depth: 0 | 1, subtaskCount: number) =>
    editing?.kind === "edit" && editing.id === item.id ? (
      <TaskEditor key={`edit-${item.id}`} initial={item} isSubtask={depth === 1} now={now} tz={tz} onSave={(v) => saveEdit(item, v)} onCancel={() => setEditing(null)} />
    ) : (
      <TaskRow key={item.id} item={item} depth={depth} subtaskCount={subtaskCount} onEdit={() => setEditing({ kind: "edit", id: item.id })} />
    );

  const empty = open.length === 0 ? (completed.length > 0 ? "done" : starred ? "starred" : "empty") : null;

  return (
    <Box
      component="section"
      aria-label={title}
      data-testid="list-card"
      sx={(t) => ({ width: 400, maxWidth: "100%", bgcolor: t.custom.card, borderRadius: 3, pb: 1, flexShrink: 0, overflow: "hidden" })}
    >
      <Box sx={{ display: "flex", alignItems: "center", pl: 2, pr: 0.5, height: 52 }}>
        <Typography component="h2" data-testid="card-title" sx={{ flex: 1, fontSize: 16, minWidth: 0, overflowWrap: "anywhere" }}>
          {title}
        </Typography>
        <IconButton aria-label="List options" disabled>
          <Icon name="more_vert" />
        </IconButton>
      </Box>
      <ButtonBase
        onClick={() => {
          setEditing({ kind: "new", key: nextKey });
          setNextKey(nextKey + 1);
        }}
        sx={{ mx: 1, px: 1.5, height: 40, gap: 1.5, borderRadius: 5, justifyContent: "flex-start", color: "primary.main", fontSize: 14, width: "calc(100% - 16px)", "&:hover": { bgcolor: "action.hover" } }}
      >
        <Icon name="add_task" size={20} />
        {addLabel}
      </ButtonBase>
      <Box role="list" aria-label={`${title} tasks`}>
        {editing?.kind === "new" && <TaskEditor key={`new-${editing.key}`} isSubtask={false} now={now} tz={tz} onSave={saveNew} onCancel={() => setEditing(null)} />}
        {open.map((node) => (
          <Box key={node.task.id}>
            {renderTask(node.task, 0, node.subtasks.length)}
            {node.subtasks.map((s) => renderTask(s, 1, 0))}
          </Box>
        ))}
      </Box>
      {empty && <EmptyState kind={empty} />}
      <CompletedSection items={completed} />
    </Box>
  );
}
