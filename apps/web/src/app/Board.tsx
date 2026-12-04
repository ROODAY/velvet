import { Box, ButtonBase, IconButton, Typography } from "@mui/material";
import type { ListSummary } from "../core/generated/ListSummary";
import { usePrefs } from "../state/prefs";
import { Icon } from "./Icon";
import { listId } from "./Sidebar";

/** A card shell; Task 7 fills in the tasks. */
function ListCard({ title, addLabel }: { title: string; addLabel: string }) {
  return (
    <Box
      component="section"
      aria-label={title}
      data-testid="list-card"
      sx={(t) => ({ width: 400, maxWidth: "100%", bgcolor: t.custom.card, borderRadius: 3, pb: 1, flexShrink: 0 })}
    >
      <Box sx={{ display: "flex", alignItems: "center", pl: 2, pr: 0.5, height: 52 }}>
        <Typography component="h2" data-testid="card-title" sx={{ flex: 1, fontSize: 16 }}>
          {title}
        </Typography>
        <IconButton aria-label="List options" disabled>
          <Icon name="more_vert" />
        </IconButton>
      </Box>
      <ButtonBase
        sx={{ mx: 1, px: 1.5, height: 40, gap: 1.5, borderRadius: 5, justifyContent: "flex-start", color: "primary.main", fontSize: 14, width: "calc(100% - 16px)" }}
      >
        <Icon name="add_task" size={20} />
        {addLabel}
      </ButtonBase>
    </Box>
  );
}

export function Board({ view, lists }: { view: "all" | "starred"; lists: ListSummary[] | undefined }) {
  const [prefs] = usePrefs();
  const cards =
    view === "starred" ? (
      <ListCard title="Starred" addLabel="Add a starred task" />
    ) : (
      lists
        ?.filter((l) => !prefs.hiddenLists.includes(listId(l.key)))
        .map((l) => <ListCard key={listId(l.key)} title={l.name} addLabel="Add a task" />)
    );
  return (
    <Box component="main" sx={{ flex: 1, minWidth: 0, overflow: "auto", display: "flex", flexWrap: "wrap", justifyContent: "center", alignItems: "flex-start", gap: 0.75, p: 0.5 }}>
      {cards}
    </Box>
  );
}
