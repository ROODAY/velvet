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
}) {
  return showDatePicker(
    context: context,
    helpText: helpText,
    initialDate: initialDate,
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
  });

  final String label;
  final VoidCallback? onPressed;
  final VoidCallback onDeleted;
  final String deleteButtonTooltipMessage;

  @override
  Widget build(BuildContext context) {
    return InputChip(
      label: Text(label),
      labelStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w400),
      backgroundColor: Colors.transparent,
      side: BorderSide(color: Theme.of(context).colorScheme.outline),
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

/// A read-only field that opens the Material date picker.
class DateField extends StatelessWidget {
  const DateField({
    super.key,
    required this.label,
    required this.ymd,
    required this.onChanged,
  });

  final String label;
  final String ymd;
  final ValueChanged<String> onChanged;

  @override
  Widget build(BuildContext context) {
    final loc = MaterialLocalizations.of(context);
    return Semantics(
      button: true,
      label: label,
      child: InkWell(
        onTap: () async {
          final picked = await showDatePicker(
            context: context,
            initialDate: clampPickable(parseYmd(ymd)),
            firstDate: firstPickable,
            lastDate: lastPickable,
          );
          if (picked != null) onChanged(formatYmd(picked));
        },
        child: InputDecorator(
          decoration: InputDecoration(
            isDense: true,
            labelText: label,
            border: const OutlineInputBorder(),
          ),
          child: Text(loc.formatMediumDate(parseYmd(ymd))),
        ),
      ),
    );
  }
}

/// "Set time": a field showing the time with a clear button, or empty.
class TimeField extends StatelessWidget {
  const TimeField({
    super.key,
    required this.hour,
    required this.minute,
    required this.now,
    required this.onChanged,
  });

  /// The wall clock now in the task zone, for the default time.
  final DateTime now;
  final int? hour;
  final int? minute;
  final ValueChanged<TimeOfDay?> onChanged;

  @override
  Widget build(BuildContext context) {
    final loc = MaterialLocalizations.of(context);
    final has = hour != null && minute != null;
    return Semantics(
      button: true,
      label: 'Set time',
      child: InkWell(
        onTap: () async {
          final t = await showTimePicker(
            context: context,
            helpText: 'Select time',
            initialTime: has
                ? TimeOfDay(hour: hour!, minute: minute!)
                : nextWholeHour(now),
          );
          if (t != null) onChanged(t);
        },
        child: InputDecorator(
          decoration: InputDecoration(
            isDense: true,
            labelText: 'Set time',
            border: const OutlineInputBorder(),
            suffixIcon: has
                ? IconButton(
                    tooltip: 'Clear time',
                    icon: const Icon(Icons.close),
                    onPressed: () => onChanged(null),
                  )
                : null,
          ),
          child: Text(
            has
                ? loc.formatTimeOfDay(TimeOfDay(hour: hour!, minute: minute!))
                : '',
          ),
        ),
      ),
    );
  }
}
