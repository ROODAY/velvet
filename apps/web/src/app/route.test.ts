import { describe, expect, it } from "vitest";
import { NO_FILTERS, encodeListName, findList, parseRoute, routeHref, searchQuery, type Route } from "./route";

describe("parseRoute", () => {
  it("reads the fixed pages, and shows the board for anything else", () => {
    expect(parseRoute("/", "")).toEqual({ page: "board" });
    expect(parseRoute("/starred", "?test=1")).toEqual({ page: "starred" });
    expect(parseRoute("/agenda", "")).toEqual({ page: "agenda" });
    expect(parseRoute("/nowhere", "")).toEqual({ page: "board" });
    expect(parseRoute("/list/", "")).toEqual({ page: "board" });
    expect(parseRoute("/list/%E0%A4", "")).toEqual({ page: "board" });
  });

  it("decodes a list's name", () => {
    expect(parseRoute("/list/Home%20stuff", "")).toEqual({ page: "list", name: "Home stuff" });
    expect(parseRoute("/list/a%2Fb", "")).toEqual({ page: "list", name: "a/b" });
    expect(parseRoute("/list/Caf%C3%A9", "")).toEqual({ page: "list", name: "Café" });
  });

  it("reads search's text and filters, with defaults for what is missing or unknown", () => {
    expect(parseRoute("/search", "")).toEqual({ page: "search", text: "", filters: NO_FILTERS });
    expect(parseRoute("/search", "?q=rep+dent&status=both&in=details&list=Home&list=My%20Tasks&test=1")).toEqual({
      page: "search",
      text: "rep dent",
      filters: { status: "Both", fields: "TitleAndDetails", lists: ["Home", "My Tasks"] },
    });
    expect(parseRoute("/search", "?q=x&status=nope&in=nope&list=")).toEqual({ page: "search", text: "x", filters: NO_FILTERS });
    expect(parseRoute("/search", "?status=completed")).toMatchObject({ filters: { status: "Completed" } });
  });
});

describe("routeHref", () => {
  it("round-trips every page", () => {
    const routes: Route[] = [
      { page: "board" },
      { page: "starred" },
      { page: "agenda" },
      { page: "list", name: "Home stuff" },
      { page: "list", name: "50% & more/less?" },
      { page: "search", text: "", filters: NO_FILTERS },
      { page: "search", text: "a&b=c", filters: { status: "Completed", fields: "TitleAndDetails", lists: ["Home", "Work"] } },
    ];
    for (const r of routes) {
      const href = routeHref(r);
      const u = new URL(href, "http://x");
      expect(parseRoute(u.pathname, u.search)).toEqual(r);
    }
  });

  it("encodes names as addresses", () => {
    expect(routeHref({ page: "list", name: "Home stuff" })).toBe("/list/Home%20stuff");
    expect(routeHref({ page: "list", name: "Inbox" })).toBe("/list/Inbox");
    expect(encodeListName("a.b")).toBe("a.b");
  });

  it("keeps other parameters and drops search's when leaving search", () => {
    expect(routeHref({ page: "starred" }, "?test=1&q=x&status=both&list=A")).toBe("/starred?test=1");
    expect(routeHref({ page: "search", text: "x", filters: NO_FILTERS }, "?test=1&status=both")).toBe("/search?test=1&q=x");
  });
});

describe("findList", () => {
  const lists = [{ name: "Home" }, { name: "home" }, { name: "Work" }];
  it("prefers the exact name, then ignores case", () => {
    expect(findList(lists, "home")).toBe(lists[1]);
    expect(findList(lists, "HOME")).toBe(lists[0]);
    expect(findList(lists, "work")).toBe(lists[2]);
    expect(findList(lists, "Play")).toBeUndefined();
  });
});

describe("searchQuery", () => {
  const lists = [
    { key: "MyTasks" as const, name: "Inbox" },
    { key: { Named: "Home" }, name: "Home" },
  ];
  it("turns names into keys, leaving out unknown ones", () => {
    expect(searchQuery("x", { status: "Both", fields: "Title", lists: ["inbox", "Gone"] }, lists)).toEqual({ text: "x", status: "Both", fields: "Title", lists: ["MyTasks"] });
  });
  it("searches every list when no name is known", () => {
    expect(searchQuery("x", { ...NO_FILTERS, lists: ["Gone"] }, lists).lists).toBeNull();
    expect(searchQuery("x", NO_FILTERS, lists).lists).toBeNull();
  });
});
