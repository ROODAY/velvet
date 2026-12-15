import { useCallback } from "react";
import { Box, Typography } from "@mui/material";
import type { EngineClient } from "../engine/client";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { ListView } from "../core/generated/ListView";
import type { TaskItem } from "../core/generated/TaskItem";
import { BoardDnd } from "../dnd/BoardDnd";
import { useRun } from "../state/useRun";
import { useView } from "../state/EngineProvider";
import { usePrefs } from "../state/prefs";
import { ListCard } from "../tasks/ListCard";
import { listId } from "../lib/listKey";

/** The page's one h1, for assistive tech only (Google's board has no visible heading). */
const hiddenSx = {
  position: "absolute",
  width: 1,
  height: 1,
  p: 0,
  m: -1,
  overflow: "hidden",
  clip: "rect(0 0 0 0)",
  whiteSpace: "nowrap",
  border: 0,
} as const;
const PageTitle = () => (
  <Typography component="h1" sx={hiddenSx}>
    Velvet
  </Typography>
);

/**
 * Google's board: one row of cards that never wraps. Cards share the width between 300 and 680 px (see `ListCard`);
 * once they reach 300 the board scrolls sideways. The row is at least as wide as the board, so few cards centre.
 */
const boardSx = {
  position: "relative",
  flex: 1,
  minWidth: 0,
  overflow: "auto",
  display: "flex",
  alignItems: "flex-start",
} as const;
// Centred with auto margins rather than `justify-content: center`, which would push an overflowing first card past
// the left edge, out of scroll reach. The auto margins collapse to 0 once the row overflows.
const rowSx = {
  display: "flex",
  flex: "0 1 auto",
  minWidth: "100%",
  boxSizing: "border-box",
  alignItems: "flex-start",
  pl: "16px",
  pr: "8px",
  "& > :first-of-type": { ml: "auto" },
  "& > :last-of-type": { mr: "auto" },
} as const;

/** One card per visible list, all from a single `allTasks` call. */
function AllBoard({ lists }: { lists: ListSummary[] }) {
  const [prefs] = usePrefs();
  const keysJson = JSON.stringify(
    lists
      .filter((l) => !prefs.hiddenLists.includes(listId(l.key)))
      .map((l) => l.key)
  );
  const fetchViews = useCallback(
    (c: EngineClient) =>
      c.call<ListView[]>({
        op: "allTasks",
        keys: JSON.parse(keysJson) as ListKey[],
      }),
    [keysJson]
  );
  const { data } = useView(fetchViews);
  const run = useRun();

  /** Keyboard list moves go to the neighbouring (or first/last) shown card's position in the full list order. */
  const moveList = (key: ListKey, action: "up" | "down" | "top" | "bottom") => {
    if (!data) return;
    const at = data.findIndex((v) => listId(v.list.key) === listId(key));
    const target =
      action === "top"
        ? 0
        : action === "bottom"
          ? data.length - 1
          : at + (action === "up" ? -1 : 1);
    if (at < 0 || target < 0 || target >= data.length || target === at) return;
    const to = lists.findIndex(
      (l) => listId(l.key) === listId(data[target].list.key)
    );
    if (to >= 0) void run({ MoveList: { list: key, to_index: to } });
  };

  return (
    <Box component="main" sx={boardSx}>
      <PageTitle />
      <Box sx={rowSx}>
        {data && (
          <BoardDnd views={data} lists={lists}>
            {data.map((v) => (
              <ListCard
                key={listId(v.list.key)}
                title={v.list.name}
                addLabel="Add a task"
                list={v.list.key}
                open={v.open}
                completed={v.completed}
                lists={lists}
                summary={v.list}
                onMoveList={(action) => moveList(v.list.key, action)}
              />
            ))}
          </BoardDnd>
        )}
      </Box>
    </Box>
  );
}

const fetchStarred = (c: EngineClient) => c.call<TaskItem[]>({ op: "starred" });

/**
 * The single Starred card. The core's starred view is flat by design (`views::starred_view` returns `TaskItem[]`; the
 * phase-2 design says "a single card of starred tasks across lists"), so there are no subtasks to pass and the card's
 * count is the number of starred tasks it shows. No completed section.
 */
function StarredBoard({ lists }: { lists: ListSummary[] }) {
  const { data } = useView(fetchStarred);
  return (
    <Box component="main" sx={boardSx}>
      <PageTitle />
      <Box sx={rowSx}>
        {data && (
          <ListCard
            title="Starred"
            addLabel="Add a starred task"
            list="MyTasks"
            starred
            open={data.map((task) => ({ task, subtasks: [] }))}
            completed={[]}
            lists={lists}
          />
        )}
      </Box>
    </Box>
  );
}

export function Board({
  view,
  lists,
}: {
  view: "all" | "starred";
  lists: ListSummary[] | undefined;
}) {
  if (view === "starred") return <StarredBoard lists={lists ?? []} />;
  return lists ? (
    <AllBoard lists={lists} />
  ) : (
    <Box component="main" sx={boardSx}>
      <PageTitle />
    </Box>
  );
}
