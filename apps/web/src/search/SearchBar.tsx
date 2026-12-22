import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Box, Button, Checkbox, Divider, IconButton, InputBase, ListItemIcon, Menu, MenuItem } from "@mui/material";
import type { ListSummary } from "../core/generated/ListSummary";
import type { SearchIn } from "../core/generated/SearchIn";
import type { SearchStatus } from "../core/generated/SearchStatus";
import type { TagSummary } from "../core/generated/TagSummary";
import type { EngineClient } from "../engine/client";
import { Icon } from "../app/Icon";
import { liveListFilter, type SearchFilters } from "../app/route";
import { navigate } from "../app/routes";
import { debounce } from "../lib/debounce";
import { PRIORITIES, isOwnPriority, priorityLabel } from "../lib/priority";
import { sortTags } from "../lib/tags";
import { useView } from "../state/EngineProvider";
import { SEARCH_FIELD_ID, closeSearch, currentSearch, leaveEditor } from "./search";

/** How long typing pauses before the results follow. */
export const SEARCH_DEBOUNCE_MS = 150;

const STATUSES: [SearchStatus, string][] = [
  ["Open", "Open"],
  ["Completed", "Completed"],
  ["Both", "Open and completed"],
];
const FIELDS: [SearchIn, string][] = [
  ["Title", "Title"],
  ["TitleAndDetails", "Title and details"],
];

const fetchTags = (c: EngineClient) => c.call<TagSummary[]>({ op: "tags" });
const fetchOwnPriorities = (c: EngineClient) => c.call<string[]>({ op: "ownPriorities" });

/** `chosen` with `value` added or, if it is there, taken out; null when none is left. */
function toggled<T>(chosen: T[] | null, value: T): T[] | null {
  const next = chosen?.includes(value) ? chosen.filter((v) => v !== value) : [...(chosen ?? []), value];
  return next.length > 0 ? next : null;
}

/** Changes the search's filters in place: the address keeps them, with no new history entry. */
export function setFilters(change: Partial<SearchFilters>): void {
  const now = currentSearch();
  if (now) navigate({ ...now, filters: { ...now.filters, ...change } }, { replace: true });
}

/** A small menu button of the filters. */
function FilterMenu({ label, name, children }: { label: string; name: string; children(close: () => void): ReactNode }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const close = () => setAnchor(null);
  return (
    <>
      <Button
        size="small"
        aria-label={`${name}: ${label}`}
        aria-haspopup="menu"
        onClick={(e) => setAnchor(e.currentTarget)}
        endIcon={<Icon name="arrow_drop_down" size={18} />}
        sx={{ flexShrink: 0, maxWidth: 200, height: 32, px: 1.5, borderRadius: 2, border: "1px solid", borderColor: "divider", color: "text.primary", fontSize: 13, fontWeight: 500, whiteSpace: "nowrap", "& .MuiButton-endIcon": { ml: 0.25 } }}
      >
        <Box component="span" sx={{ overflow: "hidden", textOverflow: "ellipsis" }}>
          {label}
        </Box>
      </Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={close} slotProps={{ list: { dense: true, "aria-label": name }, paper: { sx: { minWidth: 200 } } }}>
        {children(close)}
      </Menu>
    </>
  );
}

function Choice({ checked, label, onClick }: { checked: boolean; label: string; onClick(): void }) {
  return (
    <MenuItem role="menuitemradio" aria-checked={checked} onClick={onClick}>
      <ListItemIcon sx={{ minWidth: 32 }}>{checked && <Icon name="check" size={18} />}</ListItemIcon>
      {label}
    </MenuItem>
  );
}

/** A choice of which several can be ticked: the menu stays open. */
function Tick({ checked, label, onClick }: { checked: boolean; label: string; onClick(): void }) {
  return (
    <MenuItem role="menuitemcheckbox" aria-checked={checked} onClick={onClick}>
      <Checkbox size="small" checked={checked} tabIndex={-1} disableRipple sx={{ p: 0, mr: 1.5 }} slotProps={{ input: { "aria-hidden": true } }} />
      <Box component="span" sx={{ maxWidth: 320, overflow: "hidden", textOverflow: "ellipsis" }}>
        {label}
      </Box>
    </MenuItem>
  );
}

/**
 * Search in the top bar: the field, and the filters as small menus next to it, or on lines of their own where there is
 * no room. Typing updates the address (and so the results) after a short pause; Esc and the X close search.
 */
export function SearchBar({ text: initial, filters, lists }: { text: string; filters: SearchFilters; lists: ListSummary[] }) {
  const [text, setText] = useState(initial);
  const write = useMemo(
    () =>
      debounce((t: string) => {
        const now = currentSearch();
        if (now && now.text !== t) navigate({ ...now, text: t }, { replace: true });
      }, SEARCH_DEBOUNCE_MS),
    [],
  );
  useEffect(() => () => write.cancel(), [write]);

  // Lists renamed or deleted meanwhile leave the filter (the address too, with no new history entry); My Tasks renamed is
  // followed. The label never shows a name that names no list.
  const chosen = liveListFilter(filters.lists, lists);
  const listsBefore = useRef(lists);
  useLayoutEffect(() => {
    const live = liveListFilter(filters.lists, lists, listsBefore.current);
    listsBefore.current = lists;
    if (JSON.stringify(live) !== JSON.stringify(filters.lists)) setFilters({ lists: live });
  }, [filters.lists, lists]);
  const listLabel = chosen === null ? "All lists" : chosen.length === 1 ? chosen[0] : `${chosen.length} lists`;
  const toggleList = (name: string) => {
    write.flush();
    const lower = name.toLowerCase();
    const has = chosen?.some((n) => n.toLowerCase() === lower) ?? false;
    const next = has ? chosen!.filter((n) => n.toLowerCase() !== lower) : [...(chosen ?? []), name];
    setFilters({ lists: next.length === 0 || next.length === lists.length ? null : next });
  };
  const isChosen = (name: string) => chosen?.some((n) => n.toLowerCase() === name.toLowerCase()) ?? false;

  // Tags only on completed tasks are offered when those are searched. What is chosen is always there, to untick.
  const { data: allTags } = useView(fetchTags);
  const tags = sortTags([...new Set([...(allTags ?? []).filter((t) => filters.status !== "Open" || t.open_count > 0).map((t) => t.name), ...(filters.tags ?? [])])]);
  const { data: ownPriorities } = useView(fetchOwnPriorities);
  const chosenOwn = (filters.priorities ?? []).filter((p) => p !== null && isOwnPriority(p));
  const priorities = [...PRIORITIES.map(([p]) => p), ...new Set([...(ownPriorities ?? []), ...chosenOwn]), null];
  const labelOf = <T,>(chosen: T[] | null, any: string, one: (v: T) => string, many: string) => (chosen === null ? any : chosen.length === 1 ? one(chosen[0]!) : `${chosen.length} ${many}`);

  return (
    // Narrower than this, the field and the filters are items of the top bar itself, which wraps.
    <Box sx={{ flex: 1, minWidth: 0, display: { xs: "contents", lg: "flex" }, alignItems: "center", gap: 1, ml: 9 }}>
      <Box sx={{ flex: 1, display: { sm: "none" } }} />
      <Box
        role="search"
        sx={(t) => ({ flex: { xs: "1 0 100%", sm: "1 1 160px" }, order: { xs: 1, sm: 0 }, maxWidth: { sm: 560 }, minWidth: 160, mr: { sm: "auto", lg: 0 }, ml: { sm: 1, lg: 0 }, height: 48, display: "flex", alignItems: "center", gap: 0.5, pl: 1.5, pr: 0.5, borderRadius: 6, bgcolor: t.custom.field, "&:focus-within": { bgcolor: t.custom.card, boxShadow: 2 } })}
      >
        <Icon name="search" size={22} />
        <InputBase
          id={SEARCH_FIELD_ID}
          autoFocus
          placeholder="Search tasks"
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            write.call(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              if (leaveEditor()) return;
              write.cancel();
              closeSearch();
            } else if (e.key === "Enter") write.flush();
          }}
          inputProps={{ "aria-label": "Search tasks", spellCheck: false, autoComplete: "off" }}
          sx={{ flex: 1, fontSize: 16, ml: 0.5 }}
        />
        <IconButton
          aria-label="Close search"
          onClick={() => {
            write.cancel();
            closeSearch();
          }}
        >
          <Icon name="close" />
        </IconButton>
      </Box>
      <Box sx={{ flex: { xs: "1 0 100%", lg: "0 1 auto" }, order: { xs: 2, lg: 0 }, minWidth: 0, display: "flex", flexWrap: "wrap", gap: 1, py: 0.5 }}>
        <FilterMenu name="Status" label={STATUSES.find(([s]) => s === filters.status)![1]}>
          {(close) =>
            STATUSES.map(([s, label]) => (
              <Choice
                key={s}
                checked={filters.status === s}
                label={label}
                onClick={() => {
                  close();
                  write.flush();
                  setFilters({ status: s });
                }}
              />
            ))
          }
        </FilterMenu>
        <FilterMenu name="Search in" label={FIELDS.find(([f]) => f === filters.fields)![1]}>
          {(close) =>
            FIELDS.map(([f, label]) => (
              <Choice
                key={f}
                checked={filters.fields === f}
                label={label}
                onClick={() => {
                  close();
                  write.flush();
                  setFilters({ fields: f });
                }}
              />
            ))
          }
        </FilterMenu>
        <FilterMenu name="Lists" label={listLabel}>
          {(close) => [
            <Choice
              key="all"
              checked={chosen === null}
              label="All lists"
              onClick={() => {
                close();
                write.flush();
                setFilters({ lists: null });
              }}
            />,
            <Divider key="divider" />,
            ...lists.map((l) => <Tick key={l.name} checked={isChosen(l.name)} label={l.name} onClick={() => toggleList(l.name)} />),
          ]}
        </FilterMenu>
        <FilterMenu name="Priority" label={labelOf(filters.priorities, "Any priority", priorityLabel, "priorities")}>
          {(close) => [
            <Choice
              key="any"
              checked={filters.priorities === null}
              label="Any priority"
              onClick={() => {
                close();
                write.flush();
                setFilters({ priorities: null });
              }}
            />,
            <Divider key="divider" />,
            ...priorities.map((p) => (
              <Tick
                key={JSON.stringify(p)}
                checked={filters.priorities?.includes(p) ?? false}
                label={priorityLabel(p)}
                onClick={() => {
                  write.flush();
                  setFilters({ priorities: toggled(filters.priorities, p) });
                }}
              />
            )),
          ]}
        </FilterMenu>
        <FilterMenu name="Tags" label={labelOf(filters.tags, "Any tag", (t) => `#${t}`, "tags")}>
          {(close) => [
            <Choice
              key="any"
              checked={filters.tags === null}
              label="Any tag"
              onClick={() => {
                close();
                write.flush();
                setFilters({ tags: null });
              }}
            />,
            <Divider key="divider" />,
            ...tags.map((t) => (
              <Tick
                key={`t:${t}`}
                checked={filters.tags?.includes(t) ?? false}
                label={`#${t}`}
                onClick={() => {
                  write.flush();
                  setFilters({ tags: toggled(filters.tags, t) });
                }}
              />
            )),
          ]}
        </FilterMenu>
      </Box>
    </Box>
  );
}
