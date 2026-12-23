import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../rust/api/types.dart';
import '../ui/common/run_command.dart';
import '../ui/common/undo_snackbar.dart';
import '../ui/scope.dart';
import '../ui/task/date_time_picker.dart';
import '../ui/task/repeat_blocked.dart';
import '../util/date_labels.dart';
import '../util/nag_label.dart';
import '../util/when_parts.dart';

/// The chooser's quick answers (Custom opens the date and time picker).
enum RescheduleChoice { laterToday, tomorrow, nextWeek }

/// The hour "Later today" means.
const laterTodayHour = 17;

/// "Later today (5 PM)" is offered until 5 PM.
bool laterTodayOffered(DateTime now, tz.Location loc) =>
    zonedParts(now.millisecondsSinceEpoch, loc).h < laterTodayHour;

/// The new `when` for [choice]. Tomorrow and Next week count from today and
/// keep a timed task's time of day (a date-only task stays date-only); Later
/// today is today 17:00.
WhenDto rescheduledWhen(
  RescheduleChoice choice,
  WhenDto? current,
  DateTime now,
  tz.Location loc,
) {
  final today = todayYmd(now, loc);
  switch (choice) {
    case RescheduleChoice.laterToday:
      return partsToWhen(WhenParts(today, laterTodayHour, 0), loc);
    case RescheduleChoice.tomorrow:
      return _shifted(current, addDays(today, 1), now, loc);
    case RescheduleChoice.nextWeek:
      return _shifted(current, addDays(today, 7), now, loc);
  }
}

WhenDto _shifted(WhenDto? current, String ymd, DateTime now, tz.Location loc) {
  final p = whenToParts(current, now, loc);
  return partsToWhen(WhenParts(ymd, p.hour, p.minute), loc);
}

/// Why [task] can't be given a repeat (null when it can), for the date picker.
String? _repeatBlockedFor(VelvetScope scope, TaskItemDto task) {
  // A repeat Velvet can't edit (Taskwarrior's `every monday`) stays as it is.
  if (task.repeatText != null) return 'Repeats: ${task.repeatText}';
  var hasSubtasks = false;
  try {
    hasSubtasks = taskHasSubtasks(scope.views.viewOf(task.list), task.id);
  } on Object {
    // The list's view isn't available; judge by the task alone.
  }
  return repeatBlocked(
    isSubtask: task.parent != null,
    hasSubtasks: hasSubtasks,
    deadline: task.deadline,
    repeating: task.repeat != null,
  );
}

/// The sheet a notification's Reschedule action opens. Sends `UpdateTask`
/// with the new `when` for [taskId].
Future<void> showRescheduleSheet(BuildContext context, String taskId) async {
  final scope = VelvetScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final now = scope.clock.now();
  final task = scope.engine.task(taskId);
  final choice = await showModalBottomSheet<Object>(
    context: context,
    builder: (context) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (laterTodayOffered(now, tz.local))
            ListTile(
              title: const Text('Later today (5 PM)'),
              onTap: () => Navigator.pop(context, RescheduleChoice.laterToday),
            ),
          ListTile(
            title: const Text('Tomorrow'),
            onTap: () => Navigator.pop(context, RescheduleChoice.tomorrow),
          ),
          ListTile(
            title: const Text('Next week'),
            onTap: () => Navigator.pop(context, RescheduleChoice.nextWeek),
          ),
          ListTile(
            title: const Text('Custom'),
            onTap: () => Navigator.pop(context, 'custom'),
          ),
        ],
      ),
    ),
  );
  if (choice == null || !context.mounted) return;

  PatchRepeat repeat = const PatchRepeat.keep();
  PatchNag nag = const PatchNag.keep();
  final WhenDto when;
  if (choice is RescheduleChoice) {
    when = rescheduledWhen(choice, task?.when, now, tz.local);
  } else {
    final pick = await showDateTimePicker(
      context,
      when: task?.when,
      repeat: task?.repeat,
      nag: task?.nag,
      repeatBlocked: task == null ? null : _repeatBlockedFor(scope, task),
      deadline: task?.deadline,
    );
    if (pick == null) return;
    when = pick.when;
    nag = patchNag(task?.nag, pick.nag);
    if (pick.repeat != task?.repeat) {
      repeat = pick.repeat == null
          ? const PatchRepeat.clear()
          : PatchRepeat.set_(pick.repeat!);
    }
  }
  await runCommand(
    scope,
    CommandDto.updateTask(
      id: taskId,
      patch: TaskPatchDto(
        when: PatchWhen.set_(when),
        deadline: const PatchDate.keep(),
        repeat: repeat,
        nag: nag,
        priority: const PatchPriority.keep(),
        addTags: const [],
        removeTags: const [],
      ),
    ),
    failed: (_) => showNote(messenger, "Couldn't reschedule the task"),
  );
}
