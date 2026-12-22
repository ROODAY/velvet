import { useCallback, useMemo } from "react";
import { Box, Button, Typography } from "@mui/material";
import type { EngineClient } from "../engine/client";
import type { ListSummary } from "../core/generated/ListSummary";
import type { SearchResult } from "../core/generated/SearchResult";
import { searchQuery, searches, type SearchFilters } from "../app/route";
import { localTz, todayYmd } from "../lib/dateLabels";
import { useView } from "../state/EngineProvider";
import { useStable } from "../state/useStable";
import { FlatCard } from "../tasks/FlatCard";
import { flatRow, type FlatEntry } from "../tasks/flatEntry";
import { setFilters } from "./SearchBar";

/**
 * Search's results, in place of the board: one card, a group per list with a match (its name and count), open matches in
 * the list's sort, then completed ones. A blank search shows nothing, unless
 * it filters by priority or tag.
 */
export function SearchPage({ text, filters, lists }: { text: string; filters: SearchFilters; lists: ListSummary[] }) {
  const names = useStable(lists.map(({ key, name }) => ({ key, name })));
  const blank = !searches(text, filters);
  const query = JSON.stringify(searchQuery(text, filters, names));
  const fetch = useCallback((c: EngineClient) => (blank ? Promise.resolve(null) : c.call<SearchResult>({ op: "search", query: JSON.parse(query) })), [blank, query]);
  const { data } = useView(fetch);
  const tz = localTz();

  const entries = useMemo<FlatEntry[]>(
    () =>
      (data?.groups ?? []).flatMap((g) => {
        const key = JSON.stringify(g.list.key);
        return [
          { key: `group:${key}`, estimate: 40, kind: "group" as const, name: g.list.name, count: g.count },
          ...[...g.open, ...g.completed].map((h) => flatRow(`${key}:${h.task.id}`, h, h.parent_title)),
        ];
      }),
    [data],
  );

  if (blank || !data) return null;
  const none = data.groups.length === 0;
  return (
    <FlatCard
      title="Search results"
      entries={entries}
      lists={names}
      today={todayYmd(new Date(), tz)}
      tz={tz}
      footer={
        none && (
          <Box data-testid="no-results" sx={{ px: 2, pt: 1, pb: 2, display: "flex", flexDirection: "column", alignItems: "flex-start", gap: 1 }}>
            <Typography sx={{ fontSize: 14 }}>No tasks match</Typography>
            {data.more_in_completed && (
              <Button size="small" onClick={() => setFilters({ status: "Both" })}>
                Search completed tasks too
              </Button>
            )}
            {data.more_in_details && (
              <Button size="small" onClick={() => setFilters({ fields: "TitleAndDetails" })}>
                Search details too
              </Button>
            )}
          </Box>
        )
      }
    />
  );
}
