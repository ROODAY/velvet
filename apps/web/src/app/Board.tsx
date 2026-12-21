import { useCallback, useMemo } from "react";
import { Box, Typography } from "@mui/material";
import type { EngineClient } from "../engine/client";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { ListView } from "../core/generated/ListView";
import type { TaskItem } from "../core/generated/TaskItem";
import { BoardDnd } from "../dnd/BoardDnd";
import { HeldProvider } from "../motion/HeldProvider";
import { useView } from "../state/EngineProvider";
import { usePrefs } from "../state/prefs";
import { useMoves } from "../state/useMoves";
import { useStable } from "../state/useStable";
import { ListCard, type ListMove } from "../tasks/ListCard";
import { localTz, todayYmd } from "../lib/dateLabels";
import { type ListName, listId } from "../lib/listKey";
import { AgendaPage } from "../agenda/AgendaPage";
import { SearchPage } from "../search/SearchPage";
import type { Route } from "./routes";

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

/** The lists as their cards need them, the same array until one is added, renamed, moved or deleted. */
const useListNames = (lists: ListSummary[]): ListName[] => useStable(lists.map(({ key, name }) => ({ key, name })));

/** One card per visible list, all from a single `allTasks` call. */
function AllBoard({ lists }: { lists: ListSummary[] }) {
  const [prefs] = usePrefs();
  const names = useListNames(lists);
  const keys = useStable<ListKey[]>(
    lists
      .filter((l) => !prefs.hiddenLists.includes(listId(l.key)))
      .map((l) => l.key)
  );
  const tz = localTz();
  const today = todayYmd(new Date(), tz);
  const fetchViews = useCallback(
    (c: EngineClient) =>
      c.call<ListView[]>({
        op: "allTasks",
        keys,
      }),
    [keys]
  );
  const { data: loaded } = useView(fetchViews);
  const listOrder = useMemo(() => names.map((l) => l.key), [names]);
  const { views: data, order, move } = useMoves(loaded, listOrder);

  /** Keyboard list moves go to the neighbouring (or first/last) shown card's position in the full list order. */
  const moveList = useCallback(
    (key: ListKey, action: ListMove) => {
      const shown = order.filter((k) => keys.some((l) => listId(l) === listId(k)));
      const at = shown.findIndex((k) => listId(k) === listId(key));
      const target =
        action === "top"
          ? 0
          : action === "bottom"
            ? shown.length - 1
            : at + (action === "up" ? -1 : 1);
      if (at < 0 || target < 0 || target >= shown.length || target === at)
        return;
      const to = order.findIndex((k) => listId(k) === listId(shown[target]));
      if (to >= 0) void move({ MoveList: { list: key, to_index: to } });
    },
    [keys, order, move]
  );

  return (
    <Box component="main" sx={boardSx}>
      <PageTitle />
      <Box sx={rowSx}>
        {data && (
          <BoardDnd views={data} order={order} move={move}>
            {data.map((v) => (
              <ListCard
                key={listId(v.list.key)}
                title={v.list.name}
                addLabel="Add a task"
                list={v.list.key}
                open={v.open}
                completed={v.completed}
                lists={names}
                today={today}
                tz={tz}
                summary={v.list}
                onMoveList={moveList}
                move={move}
              />
            ))}
          </BoardDnd>
        )}
      </Box>
    </Box>
  );
}

const NONE: TaskItem[] = [];

const fetchStarred = (c: EngineClient) => c.call<TaskItem[]>({ op: "starred" });

/**
 * The single Starred card. The core's starred view is flat by design (`views::starred_view` returns `TaskItem[]`; the
 * phase-2 design says "a single card of starred tasks across lists"), so there are no subtasks to pass and the card's
 * count is the number of starred tasks it shows. No completed section.
 */
function StarredBoard({ lists }: { lists: ListSummary[] }) {
  const { data } = useView(fetchStarred);
  const names = useListNames(lists);
  const tz = localTz();
  const open = useMemo(
    () => data?.map((task) => ({ task, subtasks: [], heading: null })),
    [data]
  );
  return (
    <Box component="main" sx={boardSx}>
      <PageTitle />
      <Box sx={rowSx}>
        {open && (
          <ListCard
            title="Starred"
            addLabel="Add a starred task"
            list="MyTasks"
            starred
            open={open}
            completed={NONE}
            lists={names}
            today={todayYmd(new Date(), tz)}
            tz={tz}
          />
        )}
      </Box>
    </Box>
  );
}

export function Board({ route, lists }: { route: Route; lists: ListSummary[] | undefined }) {
  // One provider for every page, so a task completed on one is still kept when another shows.
  return (
    <HeldProvider>
      {route.page === "starred" ? (
        <StarredBoard lists={lists ?? []} />
      ) : !lists ? (
        <Box component="main" sx={boardSx}>
          <PageTitle />
        </Box>
      ) : route.page === "search" || route.page === "agenda" ? (
        <Box component="main" sx={boardSx}>
          <PageTitle />
          <Box sx={rowSx}>{route.page === "search" ? <SearchPage text={route.text} filters={route.filters} lists={lists} /> : <AgendaPage lists={lists} />}</Box>
        </Box>
      ) : (
        <AllBoard lists={lists} />
      )}
    </HeldProvider>
  );
}
