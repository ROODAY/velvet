import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../rust/api/types.dart';
import '../../util/repeat_presets.dart';
import '../../util/when_parts.dart';
import '../scope.dart';
import 'date_fields.dart';
import 'repeat_dialog.dart';

/// What the date dialog returns: the date (with a time when one was set) and
/// the repeat, if any.
class DateTimePick {
  const DateTimePick(this.when, this.repeat);
  final WhenDto when;
  final RepeatRuleDto? repeat;
}

/// The "Date and time" dialog: a month calendar (today, or [when]), a "Set
/// time" row (the next whole hour to start from), a "Repeat" row (the Repeats
/// page; [canRepeat] false disables it, for subtasks) and Cancel / Done.
/// Returns null on Cancel. Callable from anywhere (the detail screen, the add
/// sheet, a notification's Reschedule).
Future<DateTimePick?> showDateTimePicker(
  BuildContext context, {
  WhenDto? when,
  RepeatRuleDto? repeat,
  bool canRepeat = true,
  String? deadline,
}) {
  return showDialog<DateTimePick>(
    context: context,
    builder: (_) => _DateTimeDialog(
      when: when,
      repeat: repeat,
      canRepeat: canRepeat,
      deadline: deadline,
    ),
  );
}

class _DateTimeDialog extends StatefulWidget {
  const _DateTimeDialog({
    this.when,
    this.repeat,
    required this.canRepeat,
    this.deadline,
  });

  final WhenDto? when;
  final RepeatRuleDto? repeat;
  final bool canRepeat;
  final String? deadline;

  @override
  State<_DateTimeDialog> createState() => _DateTimeDialogState();
}

class _DateTimeDialogState extends State<_DateTimeDialog> {
  late WhenParts _parts;
  RepeatRuleDto? _repeat;
  // Bumped when the Repeats page moves the start date, so the calendar
  // follows.
  int _calendarGen = 0;
  bool _init = false;

  DateTime get _now =>
      tz.TZDateTime.from(PrioScope.of(context).clock.now(), tz.local);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_init) return;
    _init = true;
    _parts = whenToParts(
      widget.when,
      PrioScope.of(context).clock.now(),
      tz.local,
    );
    _repeat = widget.repeat;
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
        PrioScope.of(context).clock.now(),
        tz.local,
      );
      if (next.ymd != _parts.ymd) _calendarGen++;
      _parts = next;
    });
  }

  @override
  Widget build(BuildContext context) {
    final loc = MaterialLocalizations.of(context);
    final canRepeat = widget.canRepeat;
    return Dialog(
      insetPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 24),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 360),
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              CalendarDatePicker(
                key: ValueKey(_calendarGen),
                initialDate: clampPickable(parseYmd(_parts.ymd)),
                firstDate: firstPickable,
                lastDate: lastPickable,
                onDateChanged: (d) =>
                    setState(() => _parts = _parts.withYmd(formatYmd(d))),
              ),
              const Divider(height: 1),
              ListTile(
                leading: const Icon(Icons.schedule),
                title: _parts.hasTime
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: InputChip(
                          label: Text(
                            loc.formatTimeOfDay(
                              TimeOfDay(
                                hour: _parts.hour!,
                                minute: _parts.minute!,
                              ),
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
              ListTile(
                enabled: canRepeat,
                leading: const Icon(Icons.repeat),
                title: _repeat != null
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: InputChip(
                          label: Text(repeatLabel(_repeat!, _parts.ymd)),
                          onPressed: canRepeat ? _openRepeat : null,
                          onDeleted: () => setState(() => _repeat = null),
                          deleteButtonTooltipMessage: 'End repeating',
                        ),
                      )
                    : const Text('Repeat'),
                subtitle: canRepeat
                    ? null
                    : const Text('Subtasks can\'t repeat'),
                onTap: canRepeat ? _openRepeat : null,
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(8, 8, 16, 12),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.end,
                  children: [
                    TextButton(
                      onPressed: () => Navigator.of(context).pop(),
                      child: const Text('Cancel'),
                    ),
                    const SizedBox(width: 8),
                    FilledButton(
                      onPressed: () => Navigator.of(context).pop(
                        DateTimePick(partsToWhen(_parts, tz.local), _repeat),
                      ),
                      child: const Text('Done'),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// "Daily", "Weekly on Thursday" or the full summary for a custom rule.
String repeatLabel(RepeatRuleDto rule, String startsYmd) {
  final p = presetOf(rule, startsYmd);
  return p == null || p == Preset.none
      ? repeatSummary(rule)
      : presetLabel(p, startsYmd);
}
