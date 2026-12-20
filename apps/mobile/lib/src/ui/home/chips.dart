import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';

/// The deadline icon, shared by the row chips and the detail screen.
const deadlineIcon = Icons.ads_click;

class _Chip extends StatelessWidget {
  const _Chip({
    required this.icon,
    required this.label,
    required this.accent,
    this.overdue = false,
    this.trailing,
  });

  final IconData icon;
  final String label;
  final bool accent;
  final bool overdue;
  final IconData? trailing;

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
        if (trailing != null) ...[
          const SizedBox(width: 6),
          Icon(trailing, size: 18, color: color),
        ],
      ],
    );
  }
}

/// The task's date (and time) with a repeat icon when it repeats. An overdue
/// one is red, today's uses the primary colour. Renders nothing for a malformed value.
class DateChip extends StatelessWidget {
  const DateChip({
    super.key,
    required this.when,
    required this.overdue,
    required this.repeating,
    required this.now,
    required this.today,
  });

  final WhenDto when;
  final bool overdue;
  final bool repeating;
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
      trailing: repeating ? Icons.repeat : null,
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
