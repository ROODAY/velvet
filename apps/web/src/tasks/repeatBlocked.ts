/**
 * Why a task can't repeat, or null when it can. Mirrors the core's refusals
 * (a subtask, a task with subtasks, a task with a deadline); the first match wins.
 * A task that already `repeating` (as saved) is never blocked: its repeat stays editable and endable even if it
 * got into an inconsistent state, for example by sync.
 * `hasSubtasks` counts every subtask that isn't deleted, completed ones too, as the core does.
 */
export function repeatBlocked(t: { isSubtask: boolean; hasSubtasks: boolean; deadline: string | null; repeating: boolean }): string | null {
  if (t.repeating) return null;
  if (t.isSubtask) return "Subtasks can't repeat.";
  if (t.hasSubtasks) return "Tasks with subtasks can't repeat.";
  if (t.deadline !== null) return "Remove the deadline to repeat this task.";
  return null;
}
