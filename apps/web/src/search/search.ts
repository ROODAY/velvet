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

/**
 * Opens search with `tag` as its filter. In search already, it takes the place of the tags filtered by; the text and the
 * other filters stay. An open editor saves first, as Esc in it does.
 */
export function searchTag(tag: string): void {
  leaveEditor();
  const now = currentSearch();
  if (now) navigate({ ...now, filters: { ...now.filters, tags: [tag] } }, { replace: true });
  else navigate({ page: "search", text: "", filters: { ...NO_FILTERS, tags: [tag] } }, { state: OPENED_HERE });
}

/** A tag was renamed to `to` here, or deleted (null): search's filter follows it, or drops it. */
export function followTag(tag: string, to: string | null): void {
  const now = currentSearch();
  if (!now?.filters.tags?.includes(tag)) return;
  const tags = [...new Set(now.filters.tags.flatMap((t) => (t !== tag ? [t] : to === null ? [] : [to])))];
  navigate({ ...now, filters: { ...now.filters, tags: tags.length > 0 ? tags : null } }, { replace: true });
}

/**
 * Leaves a result's open editor as Esc in it does, saving, wherever the focus is (tabbed out of it, in the search field).
 * False when no editor is open. Esc on the search page does this before it closes search, so an edit isn't lost.
 */
export function leaveEditor(): boolean {
  const editor = document.querySelector("[data-testid=task-editor]");
  if (!editor) return false;
  editor.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  return true;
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
