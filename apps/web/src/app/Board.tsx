import { useCallback } from "react";
import { Box } from "@mui/material";
import type { EngineClient } from "../engine/client";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { ListView } from "../core/generated/ListView";
import type { TaskItem } from "../core/generated/TaskItem";
import { useView } from "../state/EngineProvider";
import { usePrefs } from "../state/prefs";
import { ListCard } from "../tasks/ListCard";
import { listId } from "../lib/listKey";

const boardSx = { flex: 1, minWidth: 0, overflow: "auto", display: "flex", flexWrap: "wrap", justifyContent: "center", alignItems: "flex-start", gap: 0.75, p: 0.5 } as const;

/** One card per visible list, all from a single `allTasks` call. */
function AllBoard({ lists }: { lists: ListSummary[] }) {
  const [prefs] = usePrefs();
  const keysJson = JSON.stringify(lists.filter((l) => !prefs.hiddenLists.includes(listId(l.key))).map((l) => l.key));
  const fetchViews = useCallback((c: EngineClient) => c.call<ListView[]>({ op: "allTasks", keys: JSON.parse(keysJson) as ListKey[] }), [keysJson]);
  const { data } = useView(fetchViews);
  return (
    <Box component="main" sx={boardSx}>
      {data?.map((v) => (
        <ListCard key={listId(v.list.key)} title={v.list.name} addLabel="Add a task" list={v.list.key} open={v.open} completed={v.completed} lists={lists} summary={v.list} />
      ))}
    </Box>
  );
}

const fetchStarred = (c: EngineClient) => c.call<TaskItem[]>({ op: "starred" });

/** The single Starred card: flat open tasks, no completed section. */
function StarredBoard({ lists }: { lists: ListSummary[] }) {
  const { data } = useView(fetchStarred);
  return (
    <Box component="main" sx={boardSx}>
      {data && <ListCard title="Starred" addLabel="Add a starred task" list="MyTasks" starred open={data.map((task) => ({ task, subtasks: [] }))} completed={[]} lists={lists} />}
    </Box>
  );
}

export function Board({ view, lists }: { view: "all" | "starred"; lists: ListSummary[] | undefined }) {
  if (view === "starred") return <StarredBoard lists={lists ?? []} />;
  return lists ? <AllBoard lists={lists} /> : <Box component="main" sx={boardSx} />;
}
