import { useState } from "react";
import { Box, ButtonBase, Checkbox, IconButton, Typography } from "@mui/material";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import { listId } from "../lib/listKey";
import { CreateDialog } from "../dialogs/CreateDialog";
import { localTz } from "../lib/dateLabels";
import { ListNameDialog } from "../dialogs/ListNameDialog";
import { useEngine } from "../state/EngineProvider";
import { usePrefs } from "../state/prefs";
import { useSnack } from "../tasks/Snackbar";
import { Icon } from "./Icon";
import { RouteLink, useRoute, type Route } from "./routes";

export { listId };

const rowSx = {
  display: "flex",
  alignItems: "center",
  gap: 1.5,
  height: 36,
  pl: 1.5,
  pr: 1.5,
  borderRadius: 18,
  textDecoration: "none",
  color: "text.primary",
  fontSize: 14,
  width: "100%",
  textAlign: "left",
  "&:hover": { bgcolor: "action.hover" },
} as const;

function NavItem({ to, icon, label, current }: { to: Route; icon: string; label: string; current: Route }) {
  const selected = current === to;
  return (
    <Box
      component={RouteLink}
      to={to}
      aria-current={selected ? "page" : undefined}
      sx={(t) => ({
        ...rowSx,
        ...(selected ? { bgcolor: t.custom.navSelected, color: t.custom.navSelectedText, "&:hover": { bgcolor: t.custom.navSelected } } : {}),
      })}
    >
      <Icon name={icon} size={20} />
      {label}
    </Box>
  );
}

export function Sidebar({ lists }: { lists: ListSummary[] | undefined }) {
  const engine = useEngine();
  const route = useRoute();
  const [prefs, setPrefs] = usePrefs();
  const [creating, setCreating] = useState(false);
  // The moment the create-task dialog was opened (its date and time defaults come from it); null when closed.
  const [createOpenedAt, setCreateOpenedAt] = useState<Date | null>(null);
  const snack = useSnack();

  const toggle = (key: ListKey) => {
    const id = listId(key);
    const hidden = prefs.hiddenLists.includes(id) ? prefs.hiddenLists.filter((h) => h !== id) : [...prefs.hiddenLists, id];
    setPrefs({ hiddenLists: hidden });
  };

  const create = async (name: string) => {
    if (!engine) throw new Error("Engine not ready");
    await engine.call({ op: "exec", command: { CreateList: { name } } });
    setCreating(false);
    snack("List created");
  };

  return (
    <Box component="nav" aria-label="Sidebar" sx={{ width: 232, flexShrink: 0, px: 1, pt: 0.5, overflowY: "auto" }}>
      <ButtonBase
        onClick={() => setCreateOpenedAt(new Date())}
        sx={(t) => ({
          height: 48,
          px: 2.5,
          mb: 1,
          gap: 1,
          borderRadius: 3,
          bgcolor: t.palette.mode === "dark" ? "#37393b" : "#c2e7ff",
          fontSize: 14,
          fontWeight: 500,
          color: "text.primary",
          boxShadow: 1,
        })}
      >
        <Icon name="add" />
        Create
      </ButtonBase>
      <NavItem to="/" icon="task_alt" label="All tasks" current={route} />
      <NavItem to="/starred" icon="star" label="Starred" current={route} />

      <Box sx={{ display: "flex", alignItems: "center", pl: 1.5, mt: 2, height: 32 }}>
        <Typography component="h2" sx={{ flex: 1, fontSize: 12, color: "text.secondary" }}>
          Lists
        </Typography>
        <IconButton
          size="small"
          aria-label="Toggle collapsing lists"
          aria-expanded={prefs.listsOpen}
          onClick={() => setPrefs({ listsOpen: !prefs.listsOpen })}
        >
          <Icon name={prefs.listsOpen ? "expand_less" : "expand_more"} size={20} />
        </IconButton>
      </Box>

      {prefs.listsOpen && (
        <Box role="list" aria-label="Lists">
          {lists?.map((l) => {
            const shown = !prefs.hiddenLists.includes(listId(l.key));
            return (
              <Box
                key={listId(l.key)}
                role="listitem"
                onClick={() => toggle(l.key)}
                sx={{ ...rowSx, pl: 0.5, cursor: "pointer", gap: 0.5 }}
              >
                <Checkbox
                  size="small"
                  checked={shown}
                  tabIndex={0}
                  slotProps={{ input: { "aria-label": l.name } }}
                  onClick={(e) => e.stopPropagation()}
                  onChange={() => toggle(l.key)}
                />
                <Box component="span" sx={{ flex: 1, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {l.name}
                </Box>
                <Box component="span" data-testid="open-count" sx={{ color: "text.secondary", fontSize: 12 }}>
                  {l.open_count > 0 ? l.open_count : ""}
                </Box>
              </Box>
            );
          })}
        </Box>
      )}

      <ButtonBase onClick={() => setCreating(true)} sx={{ ...rowSx, mt: 0.5, color: "text.primary" }}>
        <Icon name="add" size={20} />
        Create new list
      </ButtonBase>

      <CreateDialog open={createOpenedAt !== null} lists={lists ?? []} now={createOpenedAt ?? new Date()} tz={localTz()} onClose={() => setCreateOpenedAt(null)} />
      <ListNameDialog open={creating} title="Create new list" onSubmit={create} onClose={() => setCreating(false)} />
    </Box>
  );
}
