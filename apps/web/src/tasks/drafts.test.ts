import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Command } from "../core/generated/Command";
import type { NewTask } from "../core/generated/NewTask";
import type { ErrorKind } from "../core/generated/ErrorKind";
import type { TaskItem } from "../core/generated/TaskItem";
import type { EngineClient } from "../engine/client";
import { EngineError, type RequestBody } from "../engine/rpc";
import { type Draft, checkAccount, editDraft, keepDrafts, readDrafts, saveDraft, saveLeftDrafts, stillFits } from "./drafts";
import { draftsChanged, editorOpened } from "./openEditors";
import type { EditorValues } from "./TaskEditor";

const base: EditorValues = { title: "Before", details: "", when: null, deadline: null, repeat: null, nag: null, list: "MyTasks", starred: false, priority: null, tags: ["a"] };
const item = (over: Partial<TaskItem> = {}) => ({ id: "x", ...base, ...over }) as TaskItem;
const newTask: NewTask = { list: { Named: "Work" }, parent: null, title: "Typed", details: "more", when: null, deadline: null, starred: false, repeat: { freq: "DAILY" } as unknown as NewTask["repeat"], tags: ["a"] };

type Ran = { command: Command; taskId?: string };
/** An engine with one task; `refuse` says what it answers a command with, null for taking it. */
function engine(opts: { task?: TaskItem | null; refuse?: (c: Command) => ErrorKind | null; mode?: string; account?: object | null } = {}) {
  const ran: Ran[] = [];
  const ops: string[] = [];
  const call = (req: RequestBody): Promise<unknown> => {
    ops.push(req.op);
    if (req.op === "task") return Promise.resolve(opts.task === undefined ? item() : opts.task);
    if (req.op === "deviceMode") return Promise.resolve(opts.mode ?? "synced");
    if (req.op === "account") return Promise.resolve(opts.account ?? null);
    if (req.op !== "exec") return Promise.resolve(null);
    ran.push({ command: req.command, ...(req.taskId !== undefined && { taskId: req.taskId }) });
    const kind = opts.refuse?.(req.command) ?? null;
    return kind === null ? Promise.resolve(null) : Promise.reject(new EngineError({ kind, message: "no" }));
  };
  return { ran, ops, call: call as EngineClient["call"] };
}

const KEY = "velvet.drafts.one";
const store = (drafts: Draft[], account: string | null = null, key = KEY) => localStorage.setItem(key, JSON.stringify({ v: 1, account, drafts }));

beforeEach(() => {
  // As a browser's: the stored names are the object's own keys.
  const s = {};
  for (const [name, value] of Object.entries({
    getItem: (k: string) => (s as Record<string, string>)[k] ?? null,
    setItem: (k: string, v: string) => void ((s as Record<string, string>)[k] = v),
    removeItem: (k: string) => void delete (s as Record<string, string>)[k],
  }))
    Object.defineProperty(s, name, { value, enumerable: false, configurable: true });
  vi.stubGlobal("localStorage", s);
  vi.stubGlobal("navigator", {});
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("editDraft", () => {
  it("is what changed, with the values before", () => {
    expect(editDraft("x", { ...base, title: "Typed", tags: ["b"] }, base)).toEqual({ id: "x", patch: { title: "Typed", add_tags: ["b"], remove_tags: ["a"] }, was: { title: "Before" } });
    expect(editDraft("x", { ...base, list: { Named: "Work" } }, base)).toEqual({ id: "x", patch: {}, was: {}, move: { from: "MyTasks", to: { Named: "Work" } } });
  });
  it("is nothing when nothing changed", () => expect(editDraft("x", { ...base }, base)).toBeNull());
});

it("a field changed elsewhere since keeps the newer value", () => {
  const patch = { title: "Typed", details: "more", add_tags: ["b"] };
  expect(stillFits(patch, { title: "Before", details: "" }, item({ title: "Newer" }))).toEqual({ details: "more", add_tags: ["b"] });
  expect(stillFits(patch, { title: "Before", details: "" }, item())).toEqual(patch);
});

describe("saveDraft", () => {
  it("adds a new task with its id", async () => {
    const e = engine();
    await saveDraft(e, { id: "n", task: newTask });
    expect(e.ran).toEqual([{ command: { AddTask: newTask }, taskId: "n" }]);
  });
  it("a refused repeat is left out of a new task", async () => {
    const e = engine({ refuse: (c) => (typeof c === "object" && "AddTask" in c && c.AddTask.repeat ? "invalid_input" : null) });
    await saveDraft(e, { id: "n", task: newTask });
    expect(e.ran).toHaveLength(2);
    expect(e.ran[1]).toMatchObject({ command: { AddTask: { title: "Typed", list: { Named: "Work" }, repeat: null } }, taskId: "n" });
  });
  it("a new task whose list is gone goes to My Tasks", async () => {
    const e = engine({ refuse: (c) => (typeof c === "object" && "AddTask" in c && c.AddTask.list !== "MyTasks" ? "not_found" : null) });
    await saveDraft(e, { id: "n", task: newTask });
    expect(e.ran.at(-1)).toMatchObject({ command: { AddTask: { title: "Typed", details: "more", list: "MyTasks", parent: null } }, taskId: "n" });
  });
  it("a refused edit keeps its text", async () => {
    const e = engine({ refuse: (c) => (JSON.stringify(c).includes("nag") ? "invalid_input" : null) });
    await saveDraft(e, { id: "x", patch: { title: "Typed", nag: 5 }, was: { title: "Before", nag: null } });
    expect(e.ran.at(-1)).toEqual({ command: { UpdateTask: { id: "x", patch: { title: "Typed" } } } });
  });
  it("does nothing to a task deleted meanwhile", async () => {
    const e = engine({ task: null });
    await saveDraft(e, { id: "x", patch: { title: "Typed" }, was: { title: "Before" } });
    expect(e.ran).toEqual([]);
  });
  it("moves the task unless it was moved elsewhere since", async () => {
    const d: Draft = { id: "x", patch: {}, was: {}, move: { from: "MyTasks", to: { Named: "Work" } } };
    const e = engine();
    await saveDraft(e, d);
    expect(e.ran).toEqual([{ command: { MoveTask: { id: "x", to: { list: { Named: "Work" }, parent: null, after: null } } } }]);
    const moved = engine({ task: item({ list: { Named: "Home" } }) });
    await saveDraft(moved, d);
    expect(moved.ran).toEqual([]);
  });
});

describe("saveLeftDrafts", () => {
  it("saves every page's drafts once and removes them", async () => {
    store([{ id: "n", task: newTask }]);
    store([{ id: "m", task: newTask }], null, "velvet.drafts.two");
    const e = engine();
    for (const key of [KEY, "velvet.drafts.two", KEY]) await saveLeftDrafts(e, key);
    expect(e.ran.map((r) => r.taskId)).toEqual(["n", "m"]);
    expect(Object.keys(localStorage)).toEqual([]);
  });
  it("syncs before an edit of a task, not before an add", async () => {
    store([{ id: "n", task: newTask }]);
    const add = engine();
    await saveLeftDrafts(add, KEY);
    expect(add.ops).toEqual(["deviceMode", "account", "exec"]);
    store([{ id: "x", patch: { title: "Typed" }, was: { title: "Before" } }]);
    const edit = engine();
    await saveLeftDrafts(edit, KEY);
    expect(edit.ops).toEqual(["deviceMode", "account", "sync", "task", "exec"]);
  });
  it("drops another account's, also when the account changed since the start", async () => {
    store([{ id: "n", task: newTask }], "https://s/sync a@example.test");
    const e = engine({ account: { server: "https://s/sync", email: "b@example.test" } });
    await saveLeftDrafts(e, KEY);
    expect(e.ran).toEqual([]);
    expect(Object.keys(localStorage)).toEqual([]);
  });
  it("keeps drafts that can't be saved now", async () => {
    store([{ id: "n", task: newTask }]);
    await expect(saveLeftDrafts(engine({ refuse: () => "update_required" }), KEY)).rejects.toThrow();
    expect(readDrafts(KEY)?.drafts).toHaveLength(1);
  });
  it.each(["{not json", "null", "[]", '{"v":2,"drafts":[]}', '{"v":1}'])("ignores %s", async (raw) => {
    localStorage.setItem(KEY, raw);
    const e = engine();
    await saveLeftDrafts(e, KEY);
    expect(e.ops).toEqual([]);
  });
});

describe("checkAccount", () => {
  const b = { server: "https://s/sync", email: "b@example.test" };
  it("removes another account's drafts, and keeps this one's and those of no account", async () => {
    store([], "https://s/sync a@example.test", "velvet.drafts.a");
    store([], "https://s/sync b@example.test", "velvet.drafts.b");
    store([], null, "velvet.drafts.none");
    localStorage.setItem("velvet.prefs", "{}");
    await checkAccount(engine({ account: b }));
    expect(Object.keys(localStorage)).toEqual(["velvet.drafts.b", "velvet.drafts.none", "velvet.prefs"]);
  });
  it("removes every draft from an emptied device, also ones it can't read", async () => {
    store([], null);
    localStorage.setItem("velvet.drafts.new", '{"v":2}');
    localStorage.setItem("velvet.prefs", "{}");
    await checkAccount(engine({ mode: "welcome" }));
    expect(Object.keys(localStorage)).toEqual(["velvet.prefs"]);
  });
});

/** Web Locks: one holder per name, the others wait in order. */
function fakeLocks() {
  const held = new Map<string, Promise<unknown>>();
  const request = async (name: string, a: unknown, b?: unknown) => {
    const f = (b ?? a) as (lock: object | null) => unknown;
    if (b !== undefined && (a as LockOptions).ifAvailable && held.has(name)) return f(null);
    const before = held.get(name);
    const mine = (async () => {
      await before;
      return f({ name });
    })();
    const done = mine.then(
      () => undefined,
      () => undefined,
    );
    held.set(name, done);
    void done.then(() => held.get(name) === done && held.delete(name));
    return mine;
  };
  return { locks: { request }, held };
}

describe("keepDrafts", () => {
  type Handler = (e?: object) => void;
  let on: Record<string, Handler>;
  let draft: Draft | null;
  let close: () => void;
  const reload = vi.fn();
  const type = (title: string) => {
    draft = title === "" ? null : { id: "n", task: { ...newTask, title } };
    draftsChanged();
  };
  const stored = () => Object.keys(localStorage).map((k) => (readDrafts(k)?.drafts[0] as { task: NewTask }).task.title);
  const settle = () => vi.advanceTimersByTimeAsync(0);
  /** A page with an open editor. */
  async function page(e?: ReturnType<typeof engine>) {
    keepDrafts(() => (e ? Promise.resolve({ ...e, on: () => () => undefined } as unknown as EngineClient) : new Promise(() => undefined)));
    await settle();
  }

  beforeEach(() => {
    vi.useFakeTimers();
    on = {};
    draft = null;
    reload.mockClear();
    vi.stubGlobal("window", { addEventListener: (name: string, f: Handler) => (on[name] = f) });
    vi.stubGlobal("document", { visibilityState: "visible", addEventListener: (name: string, f: Handler) => (on[name] = f) });
    vi.stubGlobal("location", { reload });
    vi.stubGlobal("navigator", fakeLocks());
    close = editorOpened({ leave: () => Promise.resolve(true), draft: () => draft, tagEdits: () => ({ added: [], removed: [] }), setTagEdits: () => undefined });
  });
  afterEach(() => {
    close();
    vi.useRealTimers();
  });

  it("writes what is typed at once, then every moment", async () => {
    await page();
    const setItem = vi.spyOn(localStorage, "setItem");
    type("T");
    expect(stored()).toEqual(["T"]);
    type("Ty");
    type("Typ");
    expect(stored()).toEqual(["T"]);
    vi.advanceTimersByTime(300);
    expect(stored()).toEqual(["Typ"]);
    vi.advanceTimersByTime(3000);
    expect(setItem).toHaveBeenCalledTimes(2);
  });
  it("writes the last change when the page is hidden", async () => {
    await page();
    type("T");
    type("Ty");
    vi.stubGlobal("document", { visibilityState: "hidden" });
    on.visibilitychange!();
    expect(stored()).toEqual(["Ty"]);
  });
  it("removes at once what was saved, discarded or emptied", async () => {
    await page();
    type("T");
    type("Ty");
    type("");
    expect(stored()).toEqual([]);
    type("T");
    draft = null; // saved
    draftsChanged(true);
    expect(stored()).toEqual([]);
    type("T");
    close();
    expect(stored()).toEqual([]);
    vi.advanceTimersByTime(3000);
    expect(stored()).toEqual([]);
  });
  it("another page saves a live page's drafts only once it is gone", async () => {
    await page();
    type("Typed");
    const key = Object.keys(localStorage)[0]!;
    const other = engine();
    const saved = saveLeftDrafts(other, key);
    void saveLeftDrafts(other, key);
    await vi.advanceTimersByTimeAsync(5000);
    expect(other.ops).toEqual([]);
    type("Typed more");
    on.pagehide!();
    await saved;
    expect(other.ran).toMatchObject([{ command: { AddTask: { title: "Typed more" } }, taskId: "n" }]);
    expect(stored()).toEqual([]);
  });
  it("saves drafts that arrive only after their page went, not its own", async () => {
    const e = engine();
    await page(e);
    store([{ id: "m", task: newTask }]);
    on.storage!({ key: KEY, newValue: "{}" });
    await settle();
    expect(e.ran).toMatchObject([{ taskId: "m" }]);
    type("Mine");
    on.storage!({ key: Object.keys(localStorage)[0], newValue: "{}" });
    on.pagehide!();
    await settle();
    expect(stored()).toEqual(["Mine"]);
  });
  it("back from the back/forward cache it goes on", async () => {
    await page();
    type("Typed");
    on.pagehide!();
    await settle();
    on.pageshow!();
    await settle();
    expect(reload).not.toHaveBeenCalled();
    type("Typed more");
    vi.advanceTimersByTime(300);
    expect(stored()).toEqual(["Typed more"]);
    type("");
    expect(stored()).toEqual([]);
  });
  it("back from the back/forward cache it starts again when another page saved its drafts, or does it now", async () => {
    const nav = fakeLocks();
    vi.stubGlobal("navigator", nav);
    await page();
    type("Typed");
    const key = Object.keys(localStorage)[0]!;
    on.pagehide!();
    await settle();
    let done = () => {};
    void nav.locks.request(key, () => new Promise<void>((r) => (done = r)));
    on.pageshow!();
    await settle();
    expect(reload).toHaveBeenCalledTimes(1);
    done();
  });
  it("without Web Locks it writes only when the page goes", async () => {
    vi.stubGlobal("navigator", {});
    await page();
    type("Typed");
    vi.advanceTimersByTime(3000);
    expect(stored()).toEqual([]);
    on.pagehide!();
    expect(stored()).toEqual(["Typed"]);
    on.pageshow!();
    expect(stored()).toEqual([]);
    on.pagehide!();
    localStorage.removeItem(Object.keys(localStorage)[0]!);
    on.pageshow!();
    expect(reload).toHaveBeenCalledOnce();
  });
  it("goes on when nothing can be stored", async () => {
    Object.defineProperty(localStorage, "setItem", {
      value: () => {
        throw new Error("QuotaExceededError");
      },
    });
    await page();
    type("Typed");
    on.pagehide!();
    await settle();
    on.pageshow!();
    await settle();
    expect(console.error).toHaveBeenCalled();
    expect(reload).not.toHaveBeenCalled();
  });
});
