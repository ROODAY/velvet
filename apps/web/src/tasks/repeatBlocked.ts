/**
 * Why a task can't repeat, or null when it can. Mirrors the core's refusals
 * (a subtask, a task with subtasks, a task with a deadline); the first match wins.
 * `hasSubtasks` counts every subtask that isn't deleted, completed ones too, as the core does.
 */
export function repeatBlocked(t: { isSubtask: boolean; hasSubtasks: boolean; deadline: string | null }): string | null {
  if (t.isSubtask) return "Subtasks can't repeat.";
  if (t.hasSubtasks) return "Tasks with subtasks can't repeat.";
  if (t.deadline !== null) return "Remove the deadline to repeat this task.";
  return null;
}
