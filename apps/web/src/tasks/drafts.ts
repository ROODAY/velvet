// What is typed in the open editors when the page goes (a reload, closing it, following a link, a crash). A save sent to
// the worker then can be lost with the page, so it is written to localStorage, and another page, open or the next that
// starts, saves it as an ordinary edit.
import type { Command } from "../core/generated/Command";
import type { ListKey } from "../core/generated/ListKey";
import type { NewTask } from "../core/generated/NewTask";
import type { TaskItem } from "../core/generated/TaskItem";
import type { TaskPatch } from "../core/generated/TaskPatch";
import type { EngineClient } from "../engine/client";
import { type AccountState, type DeviceMode, EngineError } from "../engine/rpc";
import { listId } from "../lib/listKey";
import { editPatch } from "./editPatch";
import { onDraftsChange, openDrafts } from "./openEditors";
import type { EditorValues } from "./TaskEditor";

/** A new task with its id, so that adding it twice adds one; or what changed in a task (`was`: those values before). */
export type Draft = { id: string; task: NewTask } | { id: string; patch: TaskPatch; was: Partial<EditorValues>; move?: { from: ListKey; to: ListKey } };

/** `account`: whose tasks were on the device (null: no account's). */
type Stored = { v: 1; account: string | null; drafts: Draft[] };

type Calls = Pick<EngineClient, "call">;

/** One key per page. */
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

/** Runs `f` once the page that wrote the drafts under `key` is gone, and no other page saves them. */
const alone = (key: string, f: () => Promise<void>): Promise<void> => (navigator.locks ? navigator.locks.request(key, f) : f());

/** The drafts this page already waits for. */
const waiting = new Set<string>();

/** Saves what the page of `key` left, once it is gone. What can't be saved now stays for the next start. */
export async function saveLeftDrafts(engine: Calls, key: string): Promise<void> {
  if (waiting.has(key)) return;
  waiting.add(key);
  await alone(key, async () => {
    waiting.delete(key); // what arrives from here on needs another look
    const left = readDrafts(key);
    if (left === null) return;
    await checkAccount(engine); // the wait may have been long
    // An edit may be older than another device's: get that one first, so that `stillFits` sees it.
    if (left.drafts.some((d) => "patch" in d)) await engine.call({ op: "sync" }).catch(() => undefined);
    for (const d of readDrafts(key)?.drafts ?? []) await saveDraft(engine, d);
    localStorage.removeItem(key);
  });
}

/** The drafts are written at a change, but not again within this time: what changes meanwhile, at its end. */
const WRITE_MS = 300;

/**
 * Keeps what is typed in an open editor when the page goes. Call once, at the page's start.
 *
 * The page holds the Web Lock named as its key until it goes, however it goes: that tells the others that its drafts
 * are free to save. So it can write them while the user types, for a page that ends without a `pagehide` (a crash, a
 * phone that stops a hidden tab, Firefox closing a tab while the computer is busy). Without Web Locks it writes them on
 * `pagehide` only.
 */
export function keepDrafts(getEngine: () => Promise<EngineClient>): void {
  const mine = PREFIX + (crypto.randomUUID?.() ?? Math.random());
  const failed = (e: unknown) => console.error("couldn't save what was typed before", e);
  /** Drafts of this page are stored. */
  let stored = false;
  let gone = false;
  let reloading = false;
  /** Lets go of the lock; null while this page doesn't have it. */
  let release: (() => void) | null = null;
  /** It wrote less than `WRITE_MS` ago; and something changed since. */
  let recent = false;
  let changed = false;

  const write = () => {
    changed = false;
    if (reloading) return;
    try {
      const drafts = openDrafts();
      if (drafts.length > 0) {
        localStorage.setItem(mine, JSON.stringify({ v: 1, account, drafts } satisfies Stored));
        stored = true;
      } else if (stored) {
        localStorage.removeItem(mine);
        stored = false;
      }
    } catch (e) {
      console.error("couldn't keep what was typed", e);
    }
  };
  const writeSoon = () => {
    changed = true;
    if (recent) return;
    write();
    recent = true;
    setTimeout(() => {
      recent = false;
      if (changed) writeSoon();
    }, WRITE_MS);
  };
  /** Another page saved this one's drafts, or does it now: start again with them. */
  const reload = () => {
    reloading = true;
    location.reload();
  };
  const hold = () => {
    navigator.locks
      ?.request(mine, { ifAvailable: stored }, (lock) => {
        if (gone) return;
        if (stored && (lock === null || localStorage.getItem(mine) === null)) return reload();
        return new Promise<void>((resolve) => {
          release = resolve;
          write();
        });
      })
      .catch(failed);
  };

  onDraftsChange((now) => {
    if (release === null) return;
    // What was saved or discarded goes at once: it must not come back.
    if (now || openDrafts().length === 0) write();
    else writeSoon();
  });
  document.addEventListener("visibilitychange", () => {
    if (release !== null && document.visibilityState === "hidden") write();
  });
  window.addEventListener("pagehide", () => {
    write();
    gone = true;
    release?.(); // the page may live on in the back/forward cache, which a held lock could keep it out of
    release = null;
  });
  // Back from the back/forward cache, the editors still open: they save as usual, unless another page did it meanwhile.
  window.addEventListener("pageshow", () => {
    if (!gone) return;
    gone = false;
    if (navigator.locks) hold();
    else if (stored) {
      if (localStorage.getItem(mine) === null) return reload();
      localStorage.removeItem(mine);
      stored = false;
    }
  });
  hold();

  getEngine().then(
    (engine) => {
      const save = (key: string) => void saveLeftDrafts(engine, key).catch(failed);
      engine.on((e) => {
        if (e.type === "sync" && e.state.status !== "syncing") checkAccount(engine).catch(failed);
      });
      // Another page's drafts, also those that arrive only after it went.
      window.addEventListener("storage", (e) => {
        if (e.key?.startsWith(PREFIX) && e.key !== mine && e.newValue !== null) save(e.key);
      });
      checkAccount(engine)
        .then(() => keys().filter((key) => key !== mine).forEach(save))
        .catch(failed);
    },
    () => undefined, // the page says so
  );
}
