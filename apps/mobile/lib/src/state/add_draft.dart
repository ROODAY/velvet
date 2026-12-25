import 'dart:convert';

import '../rust/api/types.dart';

/// The add sheet's task as text, for `AppSettings.addDraft`.
String encodeDraft(NewTaskDto t) => jsonEncode({
  'title': t.title,
  'details': t.details,
  // Null is My Tasks.
  'list': switch (t.list) {
    ListKeyDto_MyTasks() => null,
    ListKeyDto_Named(:final field0) => field0,
  },
  'parent': t.parent,
  'when': switch (t.when) {
    null => null,
    WhenDto_AllDay(:final field0) => field0,
    WhenDto_At(:final field0) => field0,
  },
  'starred': t.starred,
  'priority': t.priority,
  'nag': t.nag,
  'repeat': switch (t.repeat) {
    null => null,
    final r => {
      'freq': r.freq.name,
      'interval': r.interval,
      'weekdays': [for (final w in r.weekdays) w.name],
      'monthly': switch (r.monthly) {
        null => null,
        MonthlyByDto_DayOfMonth(:final field0) => {'day': field0},
        MonthlyByDto_NthWeekday(:final n, :final weekday) => {
          'n': n,
          'weekday': weekday.name,
        },
      },
      'end': switch (r.end) {
        RepeatEndDto_Never() => null,
        RepeatEndDto_On(:final field0) => field0,
        RepeatEndDto_After(:final field0) => field0,
      },
    },
  },
});

/// Null when [raw] isn't a draft this version can read.
NewTaskDto? decodeDraft(String raw) {
  try {
    final m = jsonDecode(raw) as Map<String, dynamic>;
    final list = m['list'] as String?;
    return NewTaskDto(
      title: m['title'] as String,
      details: m['details'] as String,
      list: list == null ? const ListKeyDto.myTasks() : ListKeyDto.named(list),
      parent: m['parent'] as String?,
      when: switch (m['when']) {
        null => null,
        final int ms => WhenDto.at(
          DateTime.fromMillisecondsSinceEpoch(ms).millisecondsSinceEpoch,
        ),
        final Object day => WhenDto.allDay(_day(day)),
      },
      starred: m['starred'] as bool,
      priority: m['priority'] as String?,
      nag: m['nag'] as int?,
      repeat: switch (m['repeat']) {
        null => null,
        final Object r => _rule(r as Map<String, dynamic>),
      },
      tags: const [],
    );
  } on Object {
    return null;
  }
}

RepeatRuleDto _rule(Map<String, dynamic> m) => RepeatRuleDto(
  freq: FreqDto.values.byName(m['freq'] as String),
  interval: m['interval'] as int,
  weekdays: [for (final w in m['weekdays'] as List) _weekday(w)],
  monthly: switch (m['monthly']) {
    null => null,
    {'day': final int day} => MonthlyByDto.dayOfMonth(day),
    {'n': final int n, 'weekday': final Object w} => MonthlyByDto.nthWeekday(
      n: n,
      weekday: _weekday(w),
    ),
    _ => throw const FormatException(),
  },
  end: switch (m['end']) {
    null => const RepeatEndDto.never(),
    final int times => RepeatEndDto.after(times),
    final Object day => RepeatEndDto.on_(_day(day)),
  },
);

WeekdayDto _weekday(Object? w) => WeekdayDto.values.byName(w as String);

/// A real YYYY-MM-DD, or it throws.
String _day(Object v) {
  DateTime.parse(v as String);
  return v;
}
