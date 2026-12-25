import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Command } from "../core/generated/Command";
import type { NewTask } from "../core/generated/NewTask";
import type { ErrorKind } from "../core/generated/ErrorKind";
import type { TaskItem } from "../core/generated/TaskItem";
import type { EngineClient } from "../engine/client";
import { EngineError, type RequestBody } from "../engine/rpc";
import { type Draft, checkAccount, editDraft, keepDrafts, readDrafts, saveDraft, saveLeftDrafts, stillFits } from "./drafts";
import { editorOpened } from "./openEditors";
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
    await saveLeftDrafts(e);
    await saveLeftDrafts(e);
    expect(e.ran.map((r) => r.taskId)).toEqual(["n", "m"]);
    expect(Object.keys(localStorage)).toEqual([]);
  });
  it("syncs before an edit of a task, not before an add", async () => {
    store([{ id: "n", task: newTask }]);
    const add = engine();
    await saveLeftDrafts(add);
    expect(add.ops).toEqual(["exec"]);
    store([{ id: "x", patch: { title: "Typed" }, was: { title: "Before" } }]);
    const edit = engine();
    await saveLeftDrafts(edit);
    expect(edit.ops).toEqual(["sync", "task", "exec"]);
  });
  it("keeps drafts that can't be saved now", async () => {
    store([{ id: "n", task: newTask }]);
    await expect(saveLeftDrafts(engine({ refuse: () => "update_required" }))).rejects.toThrow();
    expect(readDrafts(KEY)?.drafts).toHaveLength(1);
  });
  it.each(["{not json", "null", "[]", '{"v":2,"drafts":[]}', '{"v":1}'])("ignores %s", async (raw) => {
    localStorage.setItem(KEY, raw);
    const e = engine();
    await saveLeftDrafts(e);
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

it("a page that can't store its drafts goes, and comes back, as usual", () => {
  const on: Record<string, () => void> = {};
  const reload = vi.fn();
  vi.stubGlobal("window", { addEventListener: (name: string, f: () => void) => (on[name] = f) });
  vi.stubGlobal("location", { reload });
  Object.defineProperty(localStorage, "setItem", {
    value: () => {
      throw new Error("QuotaExceededError");
    },
  });
  const closed = editorOpened({ leave: () => Promise.resolve(true), draft: () => ({ id: "n", task: newTask }), tagEdits: () => ({ added: [], removed: [] }), setTagEdits: () => undefined });
  keepDrafts(() => new Promise(() => undefined));
  on.pagehide!();
  on.pageshow!();
  closed();
  expect(console.error).toHaveBeenCalledOnce();
  expect(reload).not.toHaveBeenCalled();
});
