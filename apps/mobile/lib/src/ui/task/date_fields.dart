import 'package:flutter/material.dart';

import '../../util/date_labels.dart';

DateTime parseYmd(String ymd) {
  final p = ymd.split('-').map(int.parse).toList();
  return DateTime(p[0], p[1], p[2]);
}

String formatYmd(DateTime d) =>
    '${d.year.toString().padLeft(4, '0')}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';

final DateTime firstPickable = DateTime(2000);
final DateTime lastPickable = DateTime(2100, 12, 31);

DateTime clampPickable(DateTime d) => d.isBefore(firstPickable)
    ? firstPickable
    : d.isAfter(lastPickable)
    ? lastPickable
    : d;

/// A date picker whose headline reads "Dec 24, 2026" (Google's format) rather
/// than "Thu, Dec 24", with no divider under it.
Future<DateTime?> showDeadlinePicker(
  BuildContext context, {
  required String helpText,
  required DateTime initialDate,
  required DateTime currentDate,
}) {
  return showDatePicker(
    context: context,
    helpText: helpText,
    initialDate: initialDate,
    // "Today" from the app's clock, not the real one (tests and goldens).
    currentDate: currentDate,
    firstDate: firstPickable,
    lastDate: lastPickable,
    calendarDelegate: const _LongYearCalendar(),
    builder: (context, child) => Theme(
      data: Theme.of(context).copyWith(
        datePickerTheme: const DatePickerThemeData(
          dividerColor: Colors.transparent,
        ),
      ),
      child: child!,
    ),
  );
}

class _LongYearCalendar extends GregorianCalendarDelegate {
  const _LongYearCalendar();

  @override
  String formatMediumDate(DateTime date, MaterialLocalizations localizations) =>
      mediumDateLabel(date.year, date.month, date.day);
}

/// The outlined chip with a × used for dates, deadlines and repeats.
class OutlinedInputChip extends StatelessWidget {
  const OutlinedInputChip({
    super.key,
    required this.label,
    required this.onPressed,
    required this.onDeleted,
    required this.deleteButtonTooltipMessage,
    this.overdue = false,
    this.semanticsLabel,
  });

  final String label;
  final VoidCallback? onPressed;
  final VoidCallback onDeleted;
  final String deleteButtonTooltipMessage;

  /// Shown in red, and said by screen readers.
  final bool overdue;

  /// What screen readers say for [label].
  final String? semanticsLabel;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return InputChip(
      label: Text(
        label,
        semanticsLabel: overdue ? 'Overdue: $label' : semanticsLabel,
        overflow: TextOverflow.ellipsis,
      ),
      labelStyle: TextStyle(
        fontSize: 14,
        fontWeight: FontWeight.w400,
        color: overdue ? s.error : null,
      ),
      backgroundColor: Colors.transparent,
      side: BorderSide(color: overdue ? s.error : s.outline),
      visualDensity: VisualDensity.compact,
      onPressed: onPressed,
      onDeleted: onDeleted,
      deleteButtonTooltipMessage: deleteButtonTooltipMessage,
    );
  }
}

/// The next whole hour after [now] (3:00 PM at 2:10 PM), the time pickers'
/// starting point. From 23:00 on there is no whole hour left in the day and a
/// time picker cannot move the date, so it starts at 23:59.
TimeOfDay nextWholeHour(DateTime now) => now.hour >= 23
    ? const TimeOfDay(hour: 23, minute: 59)
    : TimeOfDay(hour: now.hour + 1, minute: 0);
