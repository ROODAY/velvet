// What is typed in the open editors when the page goes (a reload, closing it, following a link). A save sent to the
// worker then can be lost with the page, so it is written to localStorage, which is done at once, and the next page
// that starts saves it as an ordinary edit.
import type { Command } from "../core/generated/Command";
import type { ListKey } from "../core/generated/ListKey";
import type { NewTask } from "../core/generated/NewTask";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskPatch } from "../core/generated/TaskPatch";
import type { EngineClient } from "../engine/client";
import { type AccountState, type DeviceMode, EngineError } from "../engine/rpc";
import { listId } from "../lib/listKey";
import { editPatch } from "./editPatch";
import { openDrafts } from "./openEditors";
import type { EditorValues } from "./TaskEditor";

/** A new task with its id, so that adding it twice adds one; or what changed in a task (`was`: those values before). */
export type Draft = { id: string; task: NewTask } | { id: string; patch: TaskPatch; was: Partial<EditorValues>; move?: { from: ListKey; to: ListKey } };

/** `account`: whose tasks were on the device (null: no account's). */
type Stored = { v: 1; account: string | null; drafts: Draft[] };

type Calls = Pick<EngineClient, "call">;

/** One key per page that went. */
const PREFIX = "velvet.drafts.";

/** What the editor of the task `id` would save; null when nothing changed. */
export function editDraft(id: string, v: EditorValues, base: EditorValues): Draft | null {
  const patch = editPatch(v, base);
  const move = v.list !== null && base.list !== null && listId(v.list) !== listId(base.list) ? { from: base.list, to: v.list } : undefined;
  if (Object.keys(patch).length === 0 && move === undefined) return null;
  const was = Object.fromEntries(Object.entries(base).filter(([k]) => k in patch));
  return { id, patch, was, ...(move && { move }) };
}

/** `patch` without the fields that were changed elsewhere since: the newer change stays. */
export function stillFits(patch: TaskPatch, was: Partial<EditorValues>, now: TaskItem): TaskPatch {
  const same = (k: string) => !(k in was) || JSON.stringify(was[k as keyof EditorValues]) === JSON.stringify(now[k as keyof TaskItem]);
  return Object.fromEntries(Object.entries(patch).filter(([k]) => same(k)));
}

/** Runs the first of `commands` that the core takes; none is fine. Throws when it can't save at all now. */
async function firstTaken(engine: Calls, commands: Command[], taskId?: string): Promise<void> {
  for (const command of commands) {
    try {
      await engine.call({ op: "exec", command, taskId });
      return;
    } catch (e) {
      if (!(e instanceof EngineError) || e.kind === "storage" || e.kind === "update_required") throw e;
      console.error("a draft was refused", e.kind);
    }
  }
}

/** Saves a draft. What the core refuses (a repeat without a date, a list that is gone) is left out, not the text with it. */
export async function saveDraft(engine: Calls, d: Draft): Promise<void> {
  if ("task" in d) {
    const plain: NewTask = { ...d.task, repeat: null, nag: undefined };
    const text: NewTask = { ...plain, list: "MyTasks", parent: null, priority: undefined, tags: undefined };
    return firstTaken(engine, [{ AddTask: d.task }, { AddTask: plain }, { AddTask: text }], d.id);
  }
  const now = await engine.call<TaskItem | null>({ op: "task", taskId: d.id });
  if (now === null) return; // deleted meanwhile
  const patch = stillFits(d.patch, d.was, now);
  const { title, details } = patch;
  const patches = [patch, { ...(title !== undefined && { title }), ...(details !== undefined && { details }) }].filter((p) => Object.keys(p).length > 0);
  await firstTaken(engine, patches.map((p) => ({ UpdateTask: { id: d.id, patch: p } })));
  if (d.move && listId(d.move.from) === listId(now.list)) await firstTaken(engine, [{ MoveTask: { id: d.id, to: { list: d.move.to, parent: null, after: null } } }]);
}

const keys = () => Object.keys(localStorage).filter((k) => k.startsWith(PREFIX));

/** The drafts under `key`; null when they are gone or not ones this version can read. */
export function readDrafts(key: string): Stored | null {
  try {
    const s = JSON.parse(localStorage.getItem(key) ?? "null") as Stored | null;
    return s?.v === 1 && Array.isArray(s.drafts) ? s : null;
  } catch {
    return null;
  }
}

/** Runs `f` while no other page saves or takes back the drafts under `key`. */
const alone = (key: string, f: () => void | Promise<void>): Promise<void> => (navigator.locks ? navigator.locks.request(key, f) : Promise.resolve(f()));

/** Saves what the pages before this one left. What can't be saved now stays for the next start. */
export async function saveLeftDrafts(engine: Calls): Promise<void> {
  const left = keys().flatMap((key) => readDrafts(key) ?? []);
  if (left.length === 0) return;
  // An edit may be older than another device's: get that one first, so that `stillFits` sees it.
  if (left.some((s) => s.drafts.some((d) => "patch" in d))) await engine.call({ op: "sync" }).catch(() => undefined);
  for (const key of keys()) {
    await alone(key, async () => {
      const stored = readDrafts(key);
      if (stored === null) return;
      for (const d of stored.drafts) await saveDraft(engine, d);
      localStorage.removeItem(key);
    });
  }
}

let account: string | null = null;

/** Notes whose tasks are on the device, and removes drafts of another account's, or all when the device was emptied. */
export async function checkAccount(engine: Calls): Promise<void> {
  const [mode, a] = await Promise.all([engine.call<DeviceMode>({ op: "deviceMode" }), engine.call<AccountState>({ op: "account" })]);
  account = a && `${a.server} ${a.email}`;
  for (const key of keys()) {
    const theirs = readDrafts(key)?.account ?? null;
    if (mode === "welcome" || (theirs !== null && account !== null && theirs !== account)) localStorage.removeItem(key);
  }
}

/** Keeps what is typed in an open editor when the page goes. Call once, at the page's start. */
export function keepDrafts(getEngine: () => Promise<EngineClient>): void {
  /** Where this page left its drafts. */
  let mine: string | null = null;
  let reloading = false;
  window.addEventListener("pagehide", () => {
    if (reloading) return;
    try {
      const drafts = openDrafts();
      if (drafts.length === 0) return;
      const key = PREFIX + crypto.randomUUID();
      localStorage.setItem(key, JSON.stringify({ v: 1, account, drafts } satisfies Stored));
      mine = key;
    } catch (e) {
      console.error("couldn't keep what was typed", e);
    }
  });
  // Back from the back/forward cache, the editors still open: they save as usual, unless another page did it meanwhile.
  window.addEventListener("pageshow", () => {
    const key = mine;
    if (key === null) return;
    mine = null;
    void alone(key, () => {
      if (localStorage.getItem(key) === null) {
        reloading = true;
        location.reload();
      } else localStorage.removeItem(key);
    });
  });

  const failed = (e: unknown) => console.error("couldn't save what was typed before", e);
  getEngine().then(
    (engine) => {
      engine.on((e) => {
        if (e.type === "sync" && e.state.status !== "syncing") checkAccount(engine).catch(failed);
      });
      checkAccount(engine)
        .then(() => saveLeftDrafts(engine))
        .catch(failed);
    },
    () => undefined, // the page says so
  );
}
