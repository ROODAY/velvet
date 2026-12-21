import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Box, Button, Checkbox, Divider, IconButton, InputBase, ListItemIcon, Menu, MenuItem } from "@mui/material";
import type { ListSummary } from "../core/generated/ListSummary";
import type { SearchIn } from "../core/generated/SearchIn";
import type { SearchStatus } from "../core/generated/SearchStatus";
import { Icon } from "../app/Icon";
import { liveListFilter, type SearchFilters } from "../app/route";
import { navigate } from "../app/routes";
import { debounce } from "../lib/debounce";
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
        sx={{ flexShrink: 0, height: 32, px: 1.5, borderRadius: 2, border: "1px solid", borderColor: "divider", color: "text.primary", fontSize: 13, fontWeight: 500, whiteSpace: "nowrap", "& .MuiButton-endIcon": { ml: 0.25 } }}
      >
        {label}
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

/**
 * Search in the top bar: the field, and the filters as three small menus next to it. Typing updates the address (and so
 * the results) after a short pause; Esc and the X close search.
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

  return (
    <Box sx={{ flex: 1, minWidth: 0, display: "flex", alignItems: "center", gap: 1, ml: { xs: 1, md: 9 } }}>
      <Box
        role="search"
        sx={(t) => ({ flex: "0 1 560px", minWidth: 160, height: 48, display: "flex", alignItems: "center", gap: 0.5, pl: 1.5, pr: 0.5, borderRadius: 6, bgcolor: t.custom.field, "&:focus-within": { bgcolor: t.custom.card, boxShadow: 2 } })}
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
          ...lists.map((l) => (
            <MenuItem key={l.name} role="menuitemcheckbox" aria-checked={isChosen(l.name)} onClick={() => toggleList(l.name)}>
              <Checkbox size="small" checked={isChosen(l.name)} tabIndex={-1} disableRipple sx={{ p: 0, mr: 1.5 }} slotProps={{ input: { "aria-hidden": true } }} />
              {l.name}
            </MenuItem>
          )),
        ]}
      </FilterMenu>
    </Box>
  );
}
