import { NO_FILTERS, parseRoute, type Route } from "../app/route";
import { navigate } from "../app/routes";

/** The search field's id: Ctrl+F focuses it, and leaves the key to the browser while it has focus. */
export const SEARCH_FIELD_ID = "velvet-search";

/** History state of the entry search opened from another page of the app: closing goes back to it. */
const OPENED_HERE = { velvetSearch: "opened" };

const openedHere = () => (history.state as { velvetSearch?: string } | null)?.velvetSearch === "opened";

/** Opens search, or focuses its field when it is open. Its filters start at their defaults. */
export function openSearch(): void {
  if (location.pathname === "/search") {
    document.getElementById(SEARCH_FIELD_ID)?.focus();
    return;
  }
  navigate({ page: "search", text: "", filters: NO_FILTERS }, { state: OPENED_HERE });
}

/** Returns to the page search was opened from; the board when it was opened by its address (a reload or a link). */
export function closeSearch(): void {
  if (openedHere()) history.back();
  else navigate({ page: "board" }, { replace: true });
}

/** The search page as the address has it now, or null when search is closed. */
export function currentSearch(): Extract<Route, { page: "search" }> | null {
  const r = parseRoute(location.pathname, location.search);
  return r.page === "search" ? r : null;
}
