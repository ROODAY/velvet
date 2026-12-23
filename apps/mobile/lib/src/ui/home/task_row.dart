import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../motion.dart';
import '../scope.dart';
import 'chips.dart';

/// One task: circle, title, description, chips (an open one's priority, dates
/// and tags), star. It shows what the engine's view says
/// and nothing more; completing and starring go through [TaskActions].
///
/// A [held] row is a task just completed with its circle, kept a moment
/// before it goes: it looks open with the check in its circle, takes no taps
/// and isn't read out.
class TaskRow extends StatelessWidget {
  const TaskRow(
    this.task, {
    super.key,
    this.isSubtask = false,
    this.held = false,
    this.parentTitle,
    this.prefix,
    this.prefixColor,
    this.chips,
    this.openSubtasks,
  });

  final TaskItemDto task;
  final bool isSubtask;
  final bool held;

  /// A subtask's parent, in small text above the title, where the row stands
  /// away from its parent (search, the agenda).
  final String? parentTitle;

  /// A word before the title, in [prefixColor]: the agenda's "Deadline".
  final String? prefix;
  final Color? prefixColor;

  /// Replaces an open task's date and deadline chips (the agenda, whose day
  /// headings already say the date), between its priority and its tags.
  final List<Widget>? chips;

  /// What completing the task completes besides it, when known (search and
  /// the agenda, which show no subtasks); see [TaskActions.complete].
  final int? openSubtasks;

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final s = Theme.of(context).colorScheme;
    final now = scope.clock.now();
    final today = scope.views.today;
    final done = task.completed && !held;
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
      if (task.priority case final p?) chips.add(PriorityChip(priority: p));
      if (this.chips case final own?) {
        chips.addAll(own);
      } else {
        final when = task.when;
        if (when != null) {
          chips.add(
            DateChip(
              when: when,
              overdue: task.overdue,
              repeating: task.repeat != null,
              nagging: task.nag != null,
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
      for (final t in task.tags) {
        chips.add(TagChip(tag: t));
      }
    }

    final row = InkWell(
      onTap: () => context.push('/task/${task.id}'),
      child: Padding(
        padding: EdgeInsetsDirectional.only(
          start: isSubtask ? 48 : 14,
          end: 12,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _Circle(
              task: task,
              done: done,
              held: held,
              openSubtasks: openSubtasks,
            ),
            const SizedBox(width: 4),
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (parentTitle case final parent?)
                      Text(
                        parent,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        semanticsLabel: 'Subtask of $parent',
                        style: TextStyle(
                          fontSize: 12,
                          color: s.onSurfaceVariant,
                        ),
                      ),
                    Text.rich(
                      TextSpan(
                        children: [
                          if (prefix case final p?)
                            TextSpan(
                              text: '$p  ',
                              style: TextStyle(
                                fontWeight: FontWeight.w500,
                                color: prefixColor,
                              ),
                            ),
                          TextSpan(text: task.title),
                        ],
                      ),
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
    // The same tree held or not, so an undo turns the copy back into the row
    // in place.
    return IgnorePointer(
      ignoring: held,
      child: ExcludeSemantics(excluding: held, child: row),
    );
  }
}

/// The circle: completes the task (holding its row a moment), or a completed
/// task's tick, which uncompletes it. The check fills in over [Motion.check]
/// from the tap.
class _Circle extends StatefulWidget {
  const _Circle({
    required this.task,
    required this.done,
    required this.held,
    this.openSubtasks,
  });

  final TaskItemDto task;
  final bool done;
  final bool held;
  final int? openSubtasks;

  @override
  State<_Circle> createState() => _CircleState();
}

class _CircleState extends State<_Circle> {
  /// Tapped, and the task not yet gone or held.
  bool _checking = false;

  @override
  void didUpdateWidget(_Circle old) {
    super.didUpdateWidget(old);
    if (old.held != widget.held || old.task.id != widget.task.id) {
      _checking = false;
    }
  }

  Future<void> _tap() async {
    // Already completing: a second Complete would restart (or, failing,
    // end) the hold the first one started.
    if (_checking) return;
    final actions = VelvetScope.of(context).actions;
    if (widget.done) {
      await actions.uncomplete(context, widget.task);
      return;
    }
    setState(() => _checking = true);
    await actions.complete(
      context,
      widget.task,
      hold: true,
      openSubtasks: widget.openSubtasks,
    );
    // Failed, or the list still shows it: the circle shows the task again.
    if (mounted && _checking) setState(() => _checking = false);
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final done = widget.done;
    final checked = done || widget.held || _checking;
    return Semantics(
      button: true,
      label: done ? 'Mark as not complete' : 'Mark complete',
      excludeSemantics: true,
      child: InkResponse(
        radius: 24,
        onTap: _tap,
        child: SizedBox(
          width: 48,
          height: 48,
          child: AnimatedSwitcher(
            duration: reduceMotion(context) ? Duration.zero : Motion.check,
            switchInCurve: Motion.ease,
            switchOutCurve: Motion.ease,
            transitionBuilder: (child, a) =>
                ScaleTransition(scale: a, child: child),
            child: Icon(
              checked ? Icons.check : Icons.radio_button_unchecked,
              key: ValueKey(checked),
              color: checked ? s.primary : s.onSurfaceVariant,
            ),
          ),
        ),
      ),
    );
  }
}
