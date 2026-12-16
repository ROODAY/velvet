import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../scope.dart';
import 'chips.dart';

/// One task: circle, title, description, chips, star. It shows what the engine's view says
/// and nothing more; completing and starring go through [TaskActions].
class TaskRow extends StatelessWidget {
  const TaskRow(this.task, {super.key, this.isSubtask = false});

  final TaskItemDto task;
  final bool isSubtask;

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final s = Theme.of(context).colorScheme;
    final now = scope.clock.now();
    final today = scope.views.today;
    final done = task.completed;
    final actions = scope.actions;

    // Two lines at most, so line breaks become spaces (as on the web).
    final details = task.details.trim().replaceAll(RegExp(r'\s+'), ' ');

    final chips = <Widget>[];
    if (done) {
      final at = task.completedAt;
      if (at != null) {
        chips.add(
          Text(
            completedLabel(at, tz.local),
            style: TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w400,
              color: s.onSurfaceVariant,
            ),
          ),
        );
      }
      final next = task.next;
      if (next != null) chips.add(NextChip(next: next, now: now));
    } else {
      final when = task.when;
      if (when != null) {
        chips.add(
          DateChip(
            when: when,
            repeating: task.repeat != null,
            now: now,
            today: today,
          ),
        );
      }
      final deadline = task.deadline;
      if (deadline != null) {
        chips.add(DeadlineChip(deadline: deadline, now: now, today: today));
      }
    }

    return InkWell(
      onTap: () => context.push('/task/${task.id}'),
      child: Padding(
        padding: EdgeInsetsDirectional.only(
          start: isSubtask ? 48 : 14,
          end: 12,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Semantics(
              button: true,
              label: done ? 'Mark as not complete' : 'Mark complete',
              excludeSemantics: true,
              child: InkResponse(
                radius: 24,
                onTap: () => done
                    ? actions.uncomplete(context, task)
                    : actions.complete(context, task),
                child: SizedBox(
                  width: 48,
                  height: 48,
                  child: Icon(
                    done ? Icons.check : Icons.radio_button_unchecked,
                    color: done ? s.primary : s.onSurfaceVariant,
                  ),
                ),
              ),
            ),
            const SizedBox(width: 4),
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      task.title,
                      style: TextStyle(
                        fontSize: 16,
                        height: 1.5,
                        color: done ? s.onSurfaceVariant : s.onSurface,
                        decoration: done ? TextDecoration.lineThrough : null,
                      ),
                    ),
                    if (details.isNotEmpty)
                      Text(
                        details,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: 14,
                          color: s.onSurfaceVariant,
                        ),
                      ),
                    if (chips.isNotEmpty) ...[
                      const SizedBox(height: 4),
                      Wrap(spacing: 12, runSpacing: 4, children: chips),
                    ],
                  ],
                ),
              ),
            ),
            if (!done)
              IconButton(
                tooltip: task.starred ? 'Starred' : 'Not starred',
                onPressed: () => actions.toggleStar(context, task),
                icon: Icon(
                  task.starred ? Icons.star : Icons.star_border,
                  color: task.starred ? s.primary : s.onSurfaceVariant,
                ),
              ),
          ],
        ),
      ),
    );
  }
}
