import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../../util/priorities.dart';
import '../theme.dart';

/// The deadline icon, shared by the row chips and the detail screen.
const deadlineIcon = Icons.ads_click;

/// "Keep reminding", in the chips, the date dialog and the detail screen.
const nagIcon = Icons.notifications_outlined;

/// The flag of [priority]: filled, or outlined for one of the user's own.
IconData priorityIcon(String priority) =>
    isOwnPriority(priority) ? Icons.outlined_flag : Icons.flag;

/// "Priority high", for screen readers; one of the user's own as it is spelled.
String prioritySemantics(String priority) {
  final label = priorityLabel(priority);
  return 'Priority ${isOwnPriority(priority) ? label : label.toLowerCase()}';
}

List<IconData> _marks(bool repeating, bool nagging) => [
  if (repeating) Icons.repeat,
  if (nagging) nagIcon,
];

class _Chip extends StatelessWidget {
  const _Chip({
    required this.icon,
    required this.label,
    required this.accent,
    this.overdue = false,
    this.trailing = const [],
  });

  final IconData icon;
  final String label;
  final bool accent;
  final bool overdue;
  final List<IconData> trailing;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final color = overdue
        ? s.error
        : accent
        ? s.primary
        : s.onSurfaceVariant;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 18, color: color),
        const SizedBox(width: 6),
        Flexible(
          child: Text(
            label,
            semanticsLabel: overdue ? 'Overdue: $label' : null,
            style: TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w400,
              color: color,
            ),
          ),
        ),
        for (final i in trailing) ...[
          const SizedBox(width: 6),
          Icon(i, size: 18, color: color),
        ],
      ],
    );
  }
}

/// The task's priority: a flag and its name. One line, however long the name
/// of one of the user's own.
class PriorityChip extends StatelessWidget {
  const PriorityChip({super.key, required this.priority});

  final String priority;

  @override
  Widget build(BuildContext context) {
    final color = priorityColor(Theme.of(context).colorScheme, priority);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(priorityIcon(priority), size: 18, color: color),
        const SizedBox(width: 6),
        Flexible(
          child: Text(
            priorityLabel(priority),
            semanticsLabel: prioritySemantics(priority),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: 14,
              fontWeight: FontWeight.w400,
              color: color,
            ),
          ),
        ),
      ],
    );
  }
}

/// One of the task's tags, plain text; a very long one is cut.
class TagChip extends StatelessWidget {
  const TagChip({super.key, required this.tag});

  final String tag;

  @override
  Widget build(BuildContext context) => Text(
    '#$tag',
    semanticsLabel: 'Tag $tag',
    maxLines: 1,
    overflow: TextOverflow.ellipsis,
    style: TextStyle(
      fontSize: 14,
      fontWeight: FontWeight.w400,
      color: Theme.of(context).colorScheme.onSurfaceVariant,
    ),
  );
}

/// The task's date (and time) with a repeat icon when it repeats and a bell
/// when it keeps reminding. An overdue one is red, today's uses the primary colour. Renders nothing for a malformed value.
class DateChip extends StatelessWidget {
  const DateChip({
    super.key,
    required this.when,
    required this.overdue,
    required this.repeating,
    required this.nagging,
    required this.now,
    required this.today,
  });

  final WhenDto when;
  final bool overdue;
  final bool repeating;
  final bool nagging;
  final DateTime now;
  final String today;

  @override
  Widget build(BuildContext context) {
    final label = whenLabel(when, now, tz.local);
    if (label.isEmpty) return const SizedBox.shrink();
    final day = switch (when) {
      WhenDto_AllDay(:final field0) => field0,
      WhenDto_At(:final field0) => todayYmd(
        DateTime.fromMillisecondsSinceEpoch(field0),
        tz.local,
      ),
    };
    return _Chip(
      icon: Icons.schedule,
      label: label,
      accent: day == today,
      overdue: overdue,
      trailing: _marks(repeating, nagging),
    );
  }
}

/// The task's deadline, red once its day has passed.
class DeadlineChip extends StatelessWidget {
  const DeadlineChip({
    super.key,
    required this.deadline,
    required this.now,
    required this.today,
  });

  final String deadline;
  final DateTime now;
  final String today;

  @override
  Widget build(BuildContext context) {
    final label = deadlineLabel(deadline, now, tz.local);
    if (label.isEmpty) return const SizedBox.shrink();
    return _Chip(
      icon: deadlineIcon,
      label: label,
      accent: deadline == today,
      overdue: deadline.compareTo(today) < 0,
    );
  }
}

/// A timed task's time alone, where its day is the heading above (the
/// agenda). Red once it has passed.
class TimeChip extends StatelessWidget {
  const TimeChip({
    super.key,
    required this.at,
    required this.overdue,
    required this.repeating,
    required this.nagging,
  });

  /// Milliseconds since the epoch.
  final int at;
  final bool overdue;
  final bool repeating;
  final bool nagging;

  @override
  Widget build(BuildContext context) => _Chip(
    icon: Icons.schedule,
    label: timeLabel(at, tz.local),
    accent: false,
    overdue: overdue,
    trailing: _marks(repeating, nagging),
  );
}

/// The repeat icon and the bell alone, for an all-day task whose day is the
/// heading above (the agenda), where a list row's date chip would carry them.
/// Coloured as [TimeChip].
class MarksChip extends StatelessWidget {
  const MarksChip({super.key, required this.repeating, required this.nagging});

  final bool repeating;
  final bool nagging;

  @override
  Widget build(BuildContext context) => Row(
    mainAxisSize: MainAxisSize.min,
    spacing: 6,
    children: [
      for (final i in _marks(repeating, nagging))
        Icon(
          i,
          size: 18,
          color: Theme.of(context).colorScheme.onSurfaceVariant,
        ),
    ],
  );
}

/// The list a row comes from, where rows of many lists meet (the agenda).
class ListChip extends StatelessWidget {
  const ListChip({super.key, required this.name});

  final String name;

  @override
  Widget build(BuildContext context) =>
      _Chip(icon: Icons.list, label: name, accent: false);
}

/// On a completed repeating task: when its successor is due.
class NextChip extends StatelessWidget {
  const NextChip({super.key, required this.next, required this.now});

  final WhenDto next;
  final DateTime now;

  @override
  Widget build(BuildContext context) {
    final label = nextLabel(next, now, tz.local);
    if (label.isEmpty) return const SizedBox.shrink();
    return _Chip(icon: Icons.repeat, label: label, accent: false);
  }
}
