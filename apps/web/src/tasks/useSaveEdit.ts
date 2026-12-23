import { useCallback } from "react";
import type { TaskItem } from "../core/generated/TaskItem";
import { isTaskGone } from "../lib/errorText";
import { listId, type ListName } from "../lib/listKey";
import { useRun } from "../state/useRun";
import { editPatch } from "./editPatch";
import { useSnack } from "./Snackbar";
import type { EditorValues } from "./TaskEditor";

/**
 * Saves what an editor changed in a task, then moves it if another list was chosen. "gone": the task was deleted
 * meanwhile (a message said so), and there is nothing left to edit.
 */
export function useSaveEdit(lists: ListName[]): (item: TaskItem, v: EditorValues, base: EditorValues) => Promise<"saved" | "failed" | "gone"> {
  const run = useRun();
  const snack = useSnack();
  return useCallback(
    async (item, v, base) => {
      let gone = false;
      const onError = (e: unknown) => (gone = isTaskGone(e, item.id));
      const patch = editPatch(v, base);
      if (Object.keys(patch).length > 0 && (await run({ UpdateTask: { id: item.id, patch } }, onError)) === undefined) return gone ? "gone" : "failed";
      const to = v.list;
      if (to !== null && base.list !== null && listId(to) !== listId(base.list)) {
        if ((await run({ MoveTask: { id: item.id, to: { list: to, parent: null, after: null } } }, onError)) === undefined) return gone ? "gone" : "failed";
        const name = lists.find((l) => listId(l.key) === listId(to))?.name;
        if (name !== undefined) snack(`Task moved to ${name}`, { undo: true });
      }
      return "saved";
    },
    [run, snack, lists],
  );
}
