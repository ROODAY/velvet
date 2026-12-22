/** The task editors on the page, each as what leaves it as Esc does: resolves false when the save failed. */
const open = new Set<() => Promise<boolean>>();

/** Call when an editor opens; the result, when it is gone. */
export function editorOpened(leave: () => Promise<boolean>): () => void {
  open.add(leave);
  return () => void open.delete(leave);
}

/** Saves and closes every open editor. False when a save failed: that editor stays open, with what was typed. */
export async function saveEditors(): Promise<boolean> {
  return (await Promise.all([...open].map((leave) => leave()))).every(Boolean);
}
