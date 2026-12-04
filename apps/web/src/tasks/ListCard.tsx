import { useRef, useState } from "react";
import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { Command } from "../core/generated/Command";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskNode } from "../core/generated/TaskNode";
import { Icon } from "../app/Icon";
import { localTz } from "../lib/dateLabels";
import { listId } from "../lib/listKey";
import { ListMenu } from "../menus/ListMenu";
import "../print.css";
import { useEngine } from "../state/EngineProvider";
import { CompletedSection } from "./CompletedSection";
import { EmptyState } from "./EmptyState";
import { useSnack } from "./Snackbar";
import { TaskEditor, type EditorValues } from "./TaskEditor";
import { TaskRow } from "./TaskRow";

/** `parent` is set when adding a subtask under that task. */
type Editing = { kind: "new"; key: number; parent: string | null } | { kind: "edit"; id: string } | null;

type Props = {
  title: string;
  addLabel: string;
  /** Where new tasks go. */
  list: ListKey;
  open: TaskNode[];
  completed: TaskItem[];
  /** The Starred card: new tasks are starred, and its empty state says so. */
  starred?: boolean;
  /** Every list (for moving tasks between lists). */
  lists: ListSummary[];
  /** This card's list, for its menu; absent on the Starred card, which has no list menu. */
  summary?: ListSummary;
};

export function ListCard({ title, addLabel, list, open, completed, starred = false, lists, summary }: Props) {
  const engine = useEngine();
  const snack = useSnack();
  const [editing, setEditing] = useState<Editing>(null);
  const [nextKey, setNextKey] = useState(1);
  const now = new Date();
  const tz = localTz();

  const card = useRef<HTMLElement>(null);

  /** Runs a command; false (after showing the error) when it failed. */
  const send = async (command: Command): Promise<boolean> => {
    if (!engine) return false;
    try {
      await engine.call({ op: "exec", command });
      return true;
    } catch (e) {
      snack(e instanceof Error ? e.message : String(e));
      return false;
    }
  };

  const openNew = (parent: string | null) => {
    setEditing({ kind: "new", key: nextKey, parent });
    setNextKey(nextKey + 1);
  };

  // A save that finishes after the user moved on to another editor must not close that one.
  const closeIf = (same: (e: NonNullable<Editing>) => boolean) => setEditing((cur) => (cur && same(cur) ? null : cur));

  const saveNew = async (parent: string | null, key: number, v: EditorValues, chain: boolean): Promise<boolean> => {
    const ok = await send({ AddTask: { list, parent, title: v.title, details: v.details, when: v.when, deadline: v.deadline, starred, repeat: v.repeat } });
    if (!ok) return false;
    if (chain) {
      setEditing({ kind: "new", key: nextKey, parent });
      setNextKey(nextKey + 1);
    } else closeIf((e) => e.kind === "new" && e.key === key);
    return true;
  };

  const saveEdit = async (item: TaskItem, v: EditorValues, base: EditorValues): Promise<boolean> => {
    // Only what the user changed since the editor opened; fields that changed elsewhere (sync) stay as they are.
    const patch: Extract<Command, { UpdateTask: unknown }>["UpdateTask"]["patch"] = {};
    if (v.title !== base.title) patch.title = v.title;
    if (v.details !== base.details) patch.details = v.details;
    if (JSON.stringify(v.when) !== JSON.stringify(base.when)) patch.when = v.when;
    if (v.deadline !== base.deadline) patch.deadline = v.deadline;
    if (JSON.stringify(v.repeat) !== JSON.stringify(base.repeat)) patch.repeat = v.repeat;
    if (Object.keys(patch).length > 0 && !(await send({ UpdateTask: { id: item.id, patch } }))) return false;
    closeIf((e) => e.kind === "edit" && e.id === item.id);
    return true;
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

  const renderTask = (item: TaskItem, depth: 0 | 1, subtaskCount: number, isFirst: boolean) =>
    editing?.kind === "edit" && editing.id === item.id ? (
      <TaskEditor key={`edit-${item.id}`} initial={item} isSubtask={depth === 1} now={now} tz={tz} onSave={(v, _chain, base) => saveEdit(item, v, base)} onCancel={() => setEditing(null)} />
    ) : (
      <TaskRow
        key={item.id}
        item={item}
        depth={depth}
        subtaskCount={subtaskCount}
        onEdit={() => setEditing({ kind: "edit", id: item.id })}
        menu={{ lists, isFirst: isFirst || starred, onAddSubtask: () => openNew(item.id) }}
      />
    );

  const newEditor = (parent: string | null) =>
    editing?.kind === "new" && editing.parent === parent ? (
      <TaskEditor key={`new-${editing.key}`} isSubtask={parent !== null} now={now} tz={tz} onSave={(v, chain) => saveNew(parent, editing.key, v, chain)} onCancel={() => setEditing(null)} />
    ) : null;

  const empty = open.length === 0 ? (completed.length > 0 ? "done" : starred ? "starred" : "empty") : null;

  return (
    <Box
      component="section"
      ref={card}
      aria-label={title}
      data-testid="list-card"
      sx={(t) => ({ width: 400, maxWidth: "100%", bgcolor: t.custom.card, borderRadius: 3, pb: 1, flexShrink: 0, overflow: "hidden" })}
    >
      <Box sx={{ display: "flex", alignItems: "center", pl: 2, pr: 0.5, height: 52 }}>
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
      <Box role="list" aria-label={`${title} tasks`}>
        {newEditor(null)}
        {open.map((node, i) => (
          <Box key={node.task.id}>
            {renderTask(node.task, 0, node.subtasks.length, i === 0)}
            {newEditor(node.task.id)}
            {node.subtasks.map((s, j) => renderTask(s, 1, 0, j === 0))}
          </Box>
        ))}
      </Box>
      {empty && <EmptyState kind={empty} />}
      <CompletedSection items={completed} />
    </Box>
  );
}
