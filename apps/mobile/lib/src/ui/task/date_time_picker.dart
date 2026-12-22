import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../../util/nag_label.dart';
import '../../util/repeat_presets.dart';
import '../../util/when_parts.dart';
import '../common/menu_sheet.dart';
import '../home/chips.dart' show nagIcon;
import '../scope.dart';
import 'date_fields.dart';
import 'repeat_dialog.dart';

/// What the date dialog returns: the date (with a time when one was set), the
/// repeat, if any, and the minutes between reminders, if it keeps reminding.
class DateTimePick {
  const DateTimePick(this.when, this.repeat, this.nag);
  final WhenDto when;
  final RepeatRuleDto? repeat;
  final int? nag;
}

/// The "Date and time" dialog: a month calendar (today, or [when]), a "Set
/// time" row (the next whole hour to start from), a "Repeat" row (the Repeats
/// page; a non-null [repeatBlocked] disables it and shows that reason), a
/// "Keep reminding" row (on at the interval last chosen) and Cancel / Done.
/// Returns null on Cancel. Callable from anywhere (the detail screen, the add
/// sheet, a notification's Reschedule).
Future<DateTimePick?> showDateTimePicker(
  BuildContext context, {
  WhenDto? when,
  RepeatRuleDto? repeat,
  int? nag,
  String? repeatBlocked,
  String? deadline,
}) {
  return showDialog<DateTimePick>(
    context: context,
    builder: (_) => _DateTimeDialog(
      when: when,
      repeat: repeat,
      nag: nag,
      repeatBlocked: repeatBlocked,
      deadline: deadline,
    ),
  );
}

class _DateTimeDialog extends StatefulWidget {
  const _DateTimeDialog({
    this.when,
    this.repeat,
    this.nag,
    this.repeatBlocked,
    this.deadline,
  });

  final WhenDto? when;
  final RepeatRuleDto? repeat;
  final int? nag;
  final String? repeatBlocked;
  final String? deadline;

  @override
  State<_DateTimeDialog> createState() => _DateTimeDialogState();
}

class _DateTimeDialogState extends State<_DateTimeDialog> {
  late WhenParts _parts;
  RepeatRuleDto? _repeat;
  int? _nag;
  // Bumped when the Repeats page moves the start date, so the calendar
  // follows.
  int _calendarGen = 0;
  bool _init = false;

  DateTime get _now =>
      tz.TZDateTime.from(VelvetScope.of(context).clock.now(), tz.local);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_init) return;
    _init = true;
    _parts = whenToParts(
      widget.when,
      VelvetScope.of(context).clock.now(),
      tz.local,
    );
    _repeat = widget.repeat;
    _nag = widget.nag;
  }

  Future<void> _setTime() async {
    final t = await showTimePicker(
      context: context,
      helpText: 'Select time',
      initialTime: _parts.hasTime
          ? TimeOfDay(hour: _parts.hour!, minute: _parts.minute!)
          : nextWholeHour(_now),
    );
    if (t == null || !mounted) return;
    setState(() => _parts = _parts.withTime(t.hour, t.minute));
  }

  Future<void> _openRepeat() async {
    final r = await showRepeatDialog(
      context,
      rule: _repeat,
      when: partsToWhen(_parts, tz.local),
      deadline: widget.deadline,
    );
    if (r == null || !mounted) return;
    setState(() {
      _repeat = r.rule;
      final next = whenToParts(
        r.when,
        VelvetScope.of(context).clock.now(),
        tz.local,
      );
      if (next.ymd != _parts.ymd) _calendarGen++;
      _parts = next;
    });
  }

  /// Off, a tap turns it on; on, it offers the intervals.
  Future<void> _setNag() async {
    if (_nag == null) {
      setState(() => _nag = VelvetScope.of(context).settings.lastNag);
      return;
    }
    final pick = await showMenuSheet<int>(
      context,
      header: 'Keep reminding',
      options: [
        for (final m in {...nagChoices, _nag!}.toList()..sort())
          (m, nagLabel(m)),
      ],
      selected: _nag,
    );
    if (pick != null && mounted) setState(() => _nag = pick);
  }

  void _done() {
    final nag = _nag;
    if (nag != null && nag != widget.nag) {
      VelvetScope.of(context).settings.lastNag = nag;
    }
    Navigator.of(
      context,
    ).pop(DateTimePick(partsToWhen(_parts, tz.local), _repeat, nag));
  }

  @override
  Widget build(BuildContext context) {
    final loc = MaterialLocalizations.of(context);
    final nag = _nag;
    final neverReminds =
        nag != null &&
        !_parts.hasTime &&
        VelvetScope.of(context).settings.reminderMinutes == null;
    final blocked = widget.repeatBlocked;
    final canRepeat = blocked == null;
    final divider = Divider(
      height: 1,
      thickness: 1,
      color: Theme.of(context).colorScheme.outlineVariant,
    );
    return Dialog(
      insetPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 24),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 302),
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              _MonthCalendar(
                key: ValueKey(_calendarGen),
                selected: clampPickable(parseYmd(_parts.ymd)),
                onChanged: (d) =>
                    setState(() => _parts = _parts.withYmd(formatYmd(d))),
              ),
              divider,
              ListTile(
                contentPadding: const EdgeInsets.symmetric(horizontal: 24),
                leading: const Icon(Icons.schedule),
                title: _parts.hasTime
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: OutlinedInputChip(
                          label: loc.formatTimeOfDay(
                            TimeOfDay(
                              hour: _parts.hour!,
                              minute: _parts.minute!,
                            ),
                          ),
                          onPressed: _setTime,
                          onDeleted: () =>
                              setState(() => _parts = _parts.withoutTime()),
                          deleteButtonTooltipMessage: 'Clear time',
                        ),
                      )
                    : const Text('Set time'),
                onTap: _setTime,
              ),
              divider,
              ListTile(
                contentPadding: const EdgeInsets.symmetric(horizontal: 24),
                enabled: canRepeat,
                leading: const Icon(Icons.repeat),
                title: _repeat != null
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: OutlinedInputChip(
                          label: repeatLabel(_repeat!, _parts.ymd),
                          onPressed: canRepeat ? _openRepeat : null,
                          onDeleted: () => setState(() => _repeat = null),
                          deleteButtonTooltipMessage: 'End repeating',
                        ),
                      )
                    : const Text('Repeat'),
                subtitle: blocked == null ? null : Text(blocked),
                onTap: canRepeat ? _openRepeat : null,
              ),
              divider,
              ListTile(
                contentPadding: const EdgeInsets.symmetric(horizontal: 24),
                leading: const Icon(nagIcon),
                title: nag != null
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: OutlinedInputChip(
                          label: nagLabel(nag),
                          onPressed: _setNag,
                          onDeleted: () => setState(() => _nag = null),
                          deleteButtonTooltipMessage: 'Stop reminding',
                        ),
                      )
                    : const Text('Keep reminding'),
                subtitle: neverReminds
                    ? const Text(
                        'Reminders for dates without a time are off in '
                        'Settings.',
                      )
                    : null,
                onTap: _setNag,
              ),
              divider,
              Padding(
                padding: const EdgeInsets.fromLTRB(8, 12, 24, 16),
                // A Wrap: at large text the buttons go on two lines instead of
                // overflowing.
                child: SizedBox(
                  width: double.infinity,
                  child: Wrap(
                    alignment: WrapAlignment.end,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 8,
                    children: [
                      TextButton(
                        onPressed: () => Navigator.of(context).pop(),
                        child: const Text('Cancel'),
                      ),
                      TextButton(onPressed: _done, child: const Text('Done')),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A month grid in Google Tasks' layout: the month and year centred between
/// ‹ and ›, a weekday row, and the days (the selected one in a filled circle).
class _MonthCalendar extends StatefulWidget {
  const _MonthCalendar({
    super.key,
    required this.selected,
    required this.onChanged,
  });

  final DateTime selected;
  final ValueChanged<DateTime> onChanged;

  @override
  State<_MonthCalendar> createState() => _MonthCalendarState();
}

class _MonthCalendarState extends State<_MonthCalendar> {
  late DateTime _selected = widget.selected;
  late DateTime _month = DateTime(_selected.year, _selected.month);

  bool _inRange(DateTime month) =>
      !DateTime(month.year, month.month + 1, 0).isBefore(firstPickable) &&
      !month.isAfter(lastPickable);

  void _go(int delta) {
    final next = DateTime(_month.year, _month.month + delta);
    if (_inRange(next)) setState(() => _month = next);
  }

  @override
  Widget build(BuildContext context) {
    final loc = MaterialLocalizations.of(context);
    final s = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    final first = loc.firstDayOfWeekIndex;
    final lead = (_month.weekday % 7 - first + 7) % 7;
    final days = DateTime(_month.year, _month.month + 1, 0).day;
    final rows = ((lead + days) / 7).ceil();
    final now = tz.TZDateTime.from(
      VelvetScope.of(context).clock.now(),
      tz.local,
    );
    final today = DateTime(now.year, now.month, now.day);
    bool pickable(DateTime d) =>
        !d.isBefore(firstPickable) && !d.isAfter(lastPickable);
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 8),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              IconButton(
                tooltip: loc.previousMonthTooltip,
                icon: const Icon(Icons.chevron_left),
                onPressed: _inRange(DateTime(_month.year, _month.month - 1))
                    ? () => _go(-1)
                    : null,
              ),
              Expanded(
                child: Text(
                  loc.formatMonthYear(_month),
                  textAlign: TextAlign.center,
                  style: text.titleSmall,
                ),
              ),
              IconButton(
                tooltip: loc.nextMonthTooltip,
                icon: const Icon(Icons.chevron_right),
                onPressed: _inRange(DateTime(_month.year, _month.month + 1))
                    ? () => _go(1)
                    : null,
              ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              for (var i = 0; i < 7; i++)
                Expanded(
                  child: Center(
                    child: Text(
                      loc.narrowWeekdays[(first + i) % 7],
                      style: text.bodyMedium,
                    ),
                  ),
                ),
            ],
          ),
          for (var r = 0; r < rows; r++)
            Row(
              children: [
                for (var c = 0; c < 7; c++)
                  Expanded(
                    child: _cell(
                      r * 7 + c - lead + 1,
                      days,
                      s,
                      pickable,
                      text,
                      today,
                    ),
                  ),
              ],
            ),
        ],
      ),
    );
  }

  Widget _cell(
    int day,
    int days,
    ColorScheme s,
    bool Function(DateTime) pickable,
    TextTheme text,
    DateTime today,
  ) {
    if (day < 1 || day > days) return const SizedBox(height: 40);
    final d = DateTime(_month.year, _month.month, day);
    final sel = d == _selected;
    final ok = pickable(d);
    final isToday = d == today;
    return Semantics(
      button: true,
      selected: sel,
      enabled: ok,
      label: fullDateLabel(d.year, d.month, d.day),
      excludeSemantics: true,
      onTap: ok ? () => _pick(d) : null,
      child: InkResponse(
        onTap: ok ? () => _pick(d) : null,
        radius: 20,
        containedInkWell: true,
        child: ConstrainedBox(
          // At least 40 dp, taller as the text scale grows.
          constraints: const BoxConstraints(minHeight: 40),
          child: Center(
            child: Container(
              width: 36,
              // 36 dp at normal text, taller with the text scale.
              height: math.max(
                36,
                MediaQuery.textScalerOf(context).scale(20) + 4,
              ),
              alignment: Alignment.center,
              decoration: sel
                  ? BoxDecoration(color: s.primary, shape: BoxShape.circle)
                  : isToday
                  ? BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: s.outline),
                    )
                  : null,
              child: Text(
                '$day',
                style: text.bodyMedium?.copyWith(
                  color: sel
                      ? s.onPrimary
                      : ok
                      ? s.onSurface
                      : s.onSurface.withValues(alpha: 0.38),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  void _pick(DateTime d) {
    setState(() => _selected = d);
    widget.onChanged(d);
  }
}

/// "Daily", "Weekly on Thursday" or the full summary for a custom rule.
String repeatLabel(RepeatRuleDto rule, String startsYmd) {
  final p = presetOf(rule, startsYmd);
  return p == null || p == Preset.none
      ? repeatSummary(rule)
      : presetLabel(p, startsYmd);
}
