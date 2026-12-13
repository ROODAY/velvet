import '../../rust/api/types.dart';

/// Why a task can't repeat, or null when it can. Mirrors the core's refusals
/// (a subtask, a task with subtasks, a task with a deadline); the first match
/// wins. [hasSubtasks] counts every subtask that isn't deleted, completed ones
/// too, as the core does. A task that already [repeating] (as saved) is never
/// blocked: its repeat stays editable and endable even if it got into an
/// inconsistent state, for example by sync.
String? repeatBlocked({
  required bool isSubtask,
  required bool hasSubtasks,
  required String? deadline,
  required bool repeating,
}) {
  if (repeating) return null;
  if (isSubtask) return 'Subtasks can\'t repeat.';
  if (hasSubtasks) return 'Tasks with subtasks can\'t repeat.';
  if (deadline != null) return 'Remove the deadline to repeat this task.';
  return null;
}

/// Whether [taskId] has a subtask in [view] that isn't deleted, completed ones
/// too: that is what the core refuses a repeat for.
bool taskHasSubtasks(ListViewDto view, String taskId) =>
    view.open.any((n) => n.task.id == taskId && n.subtasks.isNotEmpty) ||
    view.completed.any((t) => t.parent == taskId);
