import type { Draft } from "./drafts";
import { followChange, undoChange, type TagChange } from "../lib/tags";

/** What an editor's draft adds to its task's tags and takes from them. */
export type TagEdits = { added: string[]; removed: string[] };

export const NO_EDITS: TagEdits = { added: [], removed: [] };

type OpenEditor = {
  /** Leaves it as Esc does: resolves false when the save failed. */
  leave(): Promise<boolean>;
  /** What leaving it would save; null for nothing, or when that is saved. */
  draft(): Draft | null;
  tagEdits(): TagEdits;
  setTagEdits(edits: TagEdits): void;
};

/** The task editors on the page. */
const open = new Set<OpenEditor>();

let changed: (now: boolean) => void = () => undefined;

/** Calls `f` when what the open editors hold unsaved may have changed; `now`: some of it was saved or discarded. */
export const onDraftsChange = (f: (now: boolean) => void) => void (changed = f);

export const draftsChanged = (now = false) => changed(now);

/** Call when an editor opens; the result, when it is gone. */
export function editorOpened(editor: OpenEditor): () => void {
  open.add(editor);
  return () => {
    open.delete(editor);
    draftsChanged(true);
  };
}

/** Saves and closes every open editor. False when a save failed: that editor stays open, with what was typed. */
export async function saveEditors(): Promise<boolean> {
  return (await Promise.all([...open].map((e) => e.leave()))).every(Boolean);
}

/** What the open editors hold unsaved, for a page that goes. */
export const openDrafts = (): Draft[] => [...open].flatMap((e) => e.draft() ?? []);

/** A tag was renamed or deleted here: the drafts of the open editors follow. Returns what an Undo does to those open by then. */
export function followInEditors(change: TagChange): () => void {
  const before = new Map([...open].map((e) => [e, e.tagEdits()]));
  for (const [e, { added, removed }] of before) e.setTagEdits({ added: followChange(added, change), removed: followChange(removed, change) });
  return () => {
    for (const e of open) {
      const was = before.get(e) ?? NO_EDITS;
      const { added, removed } = e.tagEdits();
      e.setTagEdits({ added: undoChange(added, was.added, change), removed: undoChange(removed, was.removed, change) });
    }
  };
}
