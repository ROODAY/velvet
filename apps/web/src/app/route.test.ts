import { describe, expect, it } from "vitest";
import { NO_FILTERS, encodeListName, findList, liveListFilter, parseRoute, routeHref, searchQuery, type Route } from "./route";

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
      filters: { ...NO_FILTERS, status: "Both", fields: "TitleAndDetails", lists: ["Home", "My Tasks"] },
    });
    expect(parseRoute("/search", "?q=x&status=nope&in=nope&list=")).toEqual({ page: "search", text: "x", filters: NO_FILTERS });
    expect(parseRoute("/search", "?status=completed")).toMatchObject({ filters: { status: "Completed" } });
  });

  it("reads the priorities and tags of a search: no value is no priority, and any other text is harmless", () => {
    expect(parseRoute("/search", "?q=&priority=H&priority=&priority=later&priority=H&tag=phone&tag=caf%C3%A9&tag=&tag=phone")).toEqual({
      page: "search",
      text: "",
      filters: { ...NO_FILTERS, priorities: ["H", null, "later"], tags: ["phone", "café"] },
    });
    expect(parseRoute("/search", "?priority=")).toMatchObject({ filters: { priorities: [null], tags: null } });
    expect(parseRoute("/search", "?tag=")).toEqual({ page: "search", text: "", filters: NO_FILTERS });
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
      { page: "list", name: "." },
      { page: "list", name: ".." },
      { page: "list", name: "..." },
      { page: "search", text: "", filters: NO_FILTERS },
      { page: "search", text: "a&b=c", filters: { status: "Completed", fields: "TitleAndDetails", lists: ["Home", "Work"], priorities: ["H", "later on", null], tags: ["a&b", "phone"] } },
      { page: "search", text: "", filters: { ...NO_FILTERS, priorities: [null] } },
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
    expect(routeHref({ page: "list", name: "..." })).toBe("/list/...");
  });

  it("gives lists named '.' and '..' a query address, which browsers leave as it is", () => {
    expect(routeHref({ page: "list", name: "." })).toBe("/list?name=.");
    expect(routeHref({ page: "list", name: ".." }, "?test=1")).toBe("/list?test=1&name=..");
    expect(routeHref({ page: "starred" }, "?test=1&name=..")).toBe("/starred?test=1");
    expect(parseRoute("/list", "?name=")).toEqual({ page: "board" });
  });

  it("keeps other parameters and drops search's when leaving search", () => {
    expect(routeHref({ page: "starred" }, "?test=1&q=x&status=both&list=A&priority=H&tag=a")).toBe("/starred?test=1");
    expect(routeHref({ page: "search", text: "x", filters: NO_FILTERS }, "?test=1&status=both&priority=&tag=a")).toBe("/search?test=1&q=x");
    expect(routeHref({ page: "search", text: "", filters: { ...NO_FILTERS, priorities: ["H", null], tags: ["phone"] } })).toBe("/search?q=&priority=H&priority=&tag=phone");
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
    expect(searchQuery("x", { ...NO_FILTERS, status: "Both", lists: ["inbox", "Gone"] }, lists)).toEqual({ text: "x", status: "Both", fields: "Title", lists: ["MyTasks"], priorities: null, tags: null });
  });
  it("passes priorities and tags on as they are", () => {
    expect(searchQuery("", { ...NO_FILTERS, priorities: ["H", null], tags: ["phone"] }, lists)).toMatchObject({ priorities: ["H", null], tags: ["phone"] });
  });
  it("searches every list when no name is known", () => {
    expect(searchQuery("x", { ...NO_FILTERS, lists: ["Gone"] }, lists).lists).toBeNull();
    expect(searchQuery("x", NO_FILTERS, lists).lists).toBeNull();
  });
});

describe("liveListFilter", () => {
  const inbox = { key: "MyTasks" as const, name: "Inbox" };
  const home = { key: { Named: "Home" }, name: "Home" };
  const work = { key: { Named: "Work" }, name: "Work" };
  it("keeps the names of lists there are, as the lists spell them", () => {
    expect(liveListFilter(["home", "Inbox"], [inbox, home])).toEqual(["Home", "Inbox"]);
    expect(liveListFilter(null, [inbox, home])).toBeNull();
  });
  it("drops names that name no list, and is every list when none is left", () => {
    expect(liveListFilter(["Home", "Work"], [inbox, home])).toEqual(["Home"]);
    expect(liveListFilter(["Gone"], [inbox, home])).toBeNull();
  });
  it("follows a list whose key stays through a rename (My Tasks), not a named list's", () => {
    const before = [{ key: "MyTasks" as const, name: "My Tasks" }, home, work];
    expect(liveListFilter(["My Tasks", "Work"], [inbox, home, { key: { Named: "Job" }, name: "Job" }], before)).toEqual(["Inbox"]);
  });
  it("keeps the names while the lists are still loading", () => {
    expect(liveListFilter(["Home"], [])).toEqual(["Home"]);
  });
});
