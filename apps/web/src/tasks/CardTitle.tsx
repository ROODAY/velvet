import { useEffect, useRef, useState } from "react";
import { Box, ButtonBase, Divider, ListItemIcon, Menu, MenuItem } from "@mui/material";
import { Icon } from "../app/Icon";
import { RouteLink, navigate } from "../app/routes";
import { type ListName, listId } from "../lib/listKey";

const titleSx = { fontSize: 16, color: "inherit" } as const;

/** On a list's page, a rename there: the address takes the new name, with no new history entry. */
export const followRename = (name: string) => navigate({ page: "list", name }, { replace: true });

/** A card's title on the board: a link to the list's own page (only the name, so a click beside it is still the card's). */
export function CardTitleLink({ name }: { name: string }) {
  return (
    <Box
      component={RouteLink}
      to={{ page: "list", name }}
      // Not the browser's own link dragging: pressing the title picks the card up, as anywhere on its header.
      draggable={false}
      sx={{ ...titleSx, textDecoration: "none", borderRadius: 1, "&:hover": { textDecoration: "underline" } }}
    >
      {name}
    </Box>
  );
}

/** The page a choice in the title's menu went to (its menu key): that page's title takes the focus when it shows. */
let focusNext: string | null = null;

/**
 * The title of the single-list page's card: a menu of the pages it can show, Starred first, then every list in the
 * sidebar's order. Choosing one goes to its address as a new page, so Back returns, and the new page's title has the
 * focus (choosing the page shown, the menu gives the focus back to this title).
 */
export function CardSwitcher({ title, lists, current }: { title: string; lists: ListName[]; /** The list shown, or null on Starred. */ current: ListName["key"] | null }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const button = useRef<HTMLButtonElement | null>(null);
  const id = current === null ? "starred" : listId(current);
  useEffect(() => {
    if (focusNext !== id) return;
    focusNext = null;
    button.current?.focus();
  }, [id]);
  const close = () => setAnchor(null);
  const item = (label: string, selected: boolean, go: () => void, key: string) => (
    <MenuItem
      key={key}
      role="menuitemradio"
      aria-checked={selected}
      onClick={() => {
        close();
        if (selected) return;
        focusNext = key;
        go();
      }}
    >
      <ListItemIcon sx={{ minWidth: 32 }}>{selected && <Icon name="check" size={18} />}</ListItemIcon>
      {label}
    </MenuItem>
  );
  return (
    <>
      <ButtonBase
        ref={button}
        aria-haspopup="menu"
        aria-label={`${title}, choose a list`}
        onClick={(e) => setAnchor(e.currentTarget)}
        sx={{ ...titleSx, gap: 0.25, pl: 1, pr: 0.5, ml: -1, height: 36, borderRadius: 2, maxWidth: "100%", textAlign: "left", "&:hover": { bgcolor: "action.hover" } }}
      >
        <Box component="span" data-testid="card-title" sx={{ minWidth: 0, overflowWrap: "anywhere" }}>
          {title}
        </Box>
        <Icon name="arrow_drop_down" />
      </ButtonBase>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={close} slotProps={{ list: { dense: true, "aria-label": "Show" }, paper: { sx: { minWidth: 220, maxHeight: 480 } } }}>
        {item("Starred", current === null, () => navigate({ page: "starred" }), "starred")}
        <Divider />
        {lists.map((l) => item(l.name, current !== null && listId(current) === listId(l.key), () => navigate({ page: "list", name: l.name }), listId(l.key)))}
      </Menu>
    </>
  );
}
