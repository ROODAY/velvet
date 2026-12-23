import type { TaskPatch } from "../core/generated/TaskPatch";
import type { EditorValues } from "./TaskEditor";

/** Only what the user changed since the editor opened (`base`); fields that changed elsewhere (sync) stay as they are. */
export function editPatch(v: EditorValues, base: EditorValues): TaskPatch {
  const patch: TaskPatch = {};
  if (v.title !== base.title) patch.title = v.title;
  if (v.details !== base.details) patch.details = v.details;
  if (JSON.stringify(v.when) !== JSON.stringify(base.when)) patch.when = v.when;
  if (v.deadline !== base.deadline) patch.deadline = v.deadline;
  if (JSON.stringify(v.repeat) !== JSON.stringify(base.repeat)) patch.repeat = v.repeat;
  if (v.nag !== base.nag) patch.nag = v.nag;
  if (v.starred !== base.starred) patch.starred = v.starred;
  if (v.priority !== base.priority) patch.priority = v.priority;
  const added = v.tags.filter((t) => !base.tags.includes(t));
  const removed = base.tags.filter((t) => !v.tags.includes(t));
  if (added.length > 0) patch.add_tags = added;
  if (removed.length > 0) patch.remove_tags = removed;
  return patch;
}
