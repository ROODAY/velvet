import type { ListKey } from "../core/generated/ListKey";
import type { SearchIn } from "../core/generated/SearchIn";
import type { SearchQuery } from "../core/generated/SearchQuery";
import type { SearchStatus } from "../core/generated/SearchStatus";

/**
 * Search's filters as the address holds them: lists by name, priorities as stored (null among them: no priority), tags.
 * Null: any. Several in one filter find the tasks with one of them.
 */
export type SearchFilters = { status: SearchStatus; fields: SearchIn; lists: string[] | null; priorities: (string | null)[] | null; tags: string[] | null };

export const NO_FILTERS: SearchFilters = { status: "Open", fields: "Title", lists: null, priorities: null, tags: null };

/** Whether a search finds anything at all: it has text, or one of the two filters that work without. */
export const searches = (text: string, filters: SearchFilters): boolean => text.trim() !== "" || filters.priorities !== null || filters.tags !== null;

/** A page of the app. Any address that names none shows the board. */
export type Route =
  | { page: "board" }
  | { page: "starred" }
  | { page: "agenda" }
  /** A list's page, by the name in the address (as typed: it is matched against the lists ignoring case). */
  | { page: "list"; name: string }
  | { page: "search"; text: string; filters: SearchFilters };

/**
 * The query parameters pages own: search's, and the name of a list whose name can't be a path segment (`listNameParam`).
 * Any other (such as `test=1`) stays from page to page.
 */
const PAGE_PARAMS = ["q", "status", "in", "list", "priority", "tag", "name"];

/**
 * A list named "." or ".." has its name in the query (`/list?name=..`): browsers resolve those path segments, escaped or
 * not, before the app sees them.
 */
const listNameParam = (name: string): boolean => name === "." || name === "..";

const STATUS: Record<string, SearchStatus> = { completed: "Completed", both: "Both" };

/** A repeatable parameter's values, each once; null when there are none. */
function each<T>(values: T[]): T[] | null {
  return values.length > 0 ? [...new Set(values)] : null;
}

/** The page an address names. */
export function parseRoute(pathname: string, search: string): Route {
  if (pathname === "/starred") return { page: "starred" };
  if (pathname === "/agenda") return { page: "agenda" };
  if (pathname === "/search") {
    const p = new URLSearchParams(search);
    const lists = p.getAll("list").filter((n) => n !== "");
    return {
      page: "search",
      text: p.get("q") ?? "",
      filters: {
        status: STATUS[p.get("status") ?? ""] ?? "Open",
        fields: p.get("in") === "details" ? "TitleAndDetails" : "Title",
        lists: lists.length > 0 ? lists : null,
        priorities: each(p.getAll("priority").map((v) => (v === "" ? null : v))),
        tags: each(p.getAll("tag").filter((t) => t !== "")),
      },
    };
  }
  if (pathname === "/list") {
    const name = new URLSearchParams(search).get("name") ?? "";
    return name === "" ? { page: "board" } : { page: "list", name };
  }
  if (pathname.startsWith("/list/")) {
    let name: string;
    try {
      name = decodeURIComponent(pathname.slice("/list/".length));
    } catch {
      return { page: "board" };
    }
    return name === "" ? { page: "board" } : { page: "list", name };
  }
  return { page: "board" };
}

/** A list's name as an address segment: "Home stuff" is `Home%20stuff` (not for "." and "..", see `listNameParam`). */
export const encodeListName = (name: string): string => encodeURIComponent(name);

/** The address of `route`; `current` is the query string now, whose parameters other than search's are kept. */
export function routeHref(route: Route, current = ""): string {
  const p = new URLSearchParams(current);
  for (const k of PAGE_PARAMS) p.delete(k);
  let path: string;
  switch (route.page) {
    case "board":
      path = "/";
      break;
    case "starred":
      path = "/starred";
      break;
    case "agenda":
      path = "/agenda";
      break;
    case "list":
      if (listNameParam(route.name)) {
        path = "/list";
        p.set("name", route.name);
      } else path = `/list/${encodeListName(route.name)}`;
      break;
    case "search": {
      path = "/search";
      const { text, filters } = route;
      p.set("q", text);
      if (filters.status !== "Open") p.set("status", filters.status === "Completed" ? "completed" : "both");
      if (filters.fields === "TitleAndDetails") p.set("in", "details");
      for (const n of filters.lists ?? []) p.append("list", n);
      for (const v of filters.priorities ?? []) p.append("priority", v ?? "");
      for (const t of filters.tags ?? []) p.append("tag", t);
      break;
    }
  }
  const qs = p.toString();
  return qs === "" ? path : `${path}?${qs}`;
}

/** The list named `name`: the exact name first, else one that differs only in case. */
export function findList<L extends { name: string }>(lists: readonly L[], name: string): L | undefined {
  const lower = name.toLowerCase();
  return lists.find((l) => l.name === name) ?? lists.find((l) => l.name.toLowerCase() === lower);
}

/** The core's query for a search page. List names that match no list are left out; when none is left, every list is searched. */
export function searchQuery(text: string, filters: SearchFilters, lists: readonly { key: ListKey; name: string }[]): SearchQuery {
  const keys = (filters.lists ?? []).flatMap((n) => {
    const l = findList(lists, n);
    return l ? [l.key] : [];
  });
  return { text, status: filters.status, fields: filters.fields, lists: keys.length > 0 ? keys : null, priorities: filters.priorities, tags: filters.tags };
}

/**
 * The Lists filter's names that name a list now, each as the list spells it; null (every list) when none does. A name
 * whose list is gone may have followed it to a new name: `before` is the lists as they were, and one of them with the
 * same key now (My Tasks renamed: its key isn't its name) gives the new name. A named list renamed has a new key: it is
 * another list, and its old name is dropped. With no lists yet (still loading), the names stay as they are.
 */
export function liveListFilter(chosen: string[] | null, lists: readonly { key: ListKey; name: string }[], before: readonly { key: ListKey; name: string }[] = []): string[] | null {
  if (chosen === null || lists.length === 0) return chosen;
  const out: string[] = [];
  for (const n of chosen) {
    let l = findList(lists, n);
    if (!l) {
      const was = findList(before, n);
      l = was && lists.find((x) => JSON.stringify(x.key) === JSON.stringify(was.key));
    }
    if (l && !out.includes(l.name)) out.push(l.name);
  }
  return out.length > 0 ? out : null;
}

/** Same page and same address. */
export const sameRoute = (a: Route, b: Route): boolean => routeHref(a) === routeHref(b);
