import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:timezone/timezone.dart' as tz;
import 'package:velvet_android/velvet_android.dart';

import '../core/engine.dart';
import '../reminders/notifier.dart' show reminderPayload;
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/settings.dart';
import '../util/date_labels.dart';

/// The most rows of one list (or the agenda) a widget shows.
const maxWidgetRows = 200;

/// A list's id in the widget file: Starred, My Tasks, or a named list.
const starredWidgetId = 'starred';
String widgetListId(ListKeyDto key) => switch (key) {
  ListKeyDto_MyTasks() => 'my',
  ListKeyDto_Named(:final field0) => 'n:$field0',
};

/// The completions tapped in a widget and not dealt with yet; empty when Android
/// can't say.
Future<List<String>> widgetTaps() async {
  try {
    return await VelvetAndroid.widgetTaps();
  } on Object catch (e) {
    debugPrint('reading the widget taps failed: ${e.runtimeType}');
    return const [];
  }
}

/// Tells the widgets that the completion tapped as [key] has been dealt with.
/// Never throws: the row's mark then only stays until the row changes.
Future<void> widgetTapDone(String key) async {
  try {
    await VelvetAndroid.widgetTapDone(key);
  } on Object catch (e) {
    debugPrint('clearing a widget tap failed: ${e.runtimeType}');
  }
}

/// Writes what the home screen widgets show: every list, Starred and the
/// agenda, as the core orders them, open tasks only. WidgetData.kt reads it.
/// Dates go in as they are, not as labels: the widgets may be drawn on a later
/// day than the file was written.
class HomeWidgets {
  HomeWidgets(
    this._engine,
    this._settings,
    this._clock,
    Directory filesDir, {
    this.refresh = VelvetAndroid.refreshWidgets,
  }) : _file = File('${filesDir.path}/widgets.json');

  final EngineApi _engine;
  final AppSettings _settings;
  final Clock _clock;
  final File _file;

  /// Draws every placed widget again.
  final Future<void> Function() refresh;

  /// Brings the file up to date, and the widgets if it changed. Removes it when
  /// the device holds no data (Welcome): the widgets then say "Open Velvet".
  Future<void> update() async {
    final old = await _file.exists() ? await _file.readAsString() : null;
    final next = _settings.mode == DeviceMode.welcome
        ? null
        : jsonEncode(content());
    // Gone, but a killed run may have left a part of one.
    if (next == null && old == null) return _clear();
    if (next == old) return;
    if (next == null) {
      await _clear();
    } else {
      // A reader never sees half a file. Another isolate may write at the same
      // time, so each has its own temporary one.
      final part = File('${_file.path}.${identityHashCode(this)}.part');
      await part.writeAsString(next, flush: true);
      // The app may have removed the data since this (background) run began.
      await _settings.reload();
      if (_settings.mode == DeviceMode.welcome) {
        await _clear();
      } else {
        await part.rename(_file.path);
      }
    }
    await refresh();
  }

  /// Removes the file, and what a killed run left of one.
  Future<void> _clear() async {
    await for (final f in _file.parent.list()) {
      if (f.path.contains('widgets.json')) {
        // Another run may just have renamed or removed it.
        await f.delete().then<void>((_) {}, onError: (_) {});
      }
    }
  }

  @visibleForTesting
  Map<String, Object?> content() {
    final today = todayYmd(_clock.now(), tz.local);
    return {
      'lists': [
        _list(starredWidgetId, 'Starred', _engine.starred(today).open),
        for (final l in _engine.lists(today))
          _list(
            widgetListId(l.key),
            l.name,
            _engine.listView(l.key, today).open,
          ),
      ],
      // Not read by the widgets: they draw times and what is late themselves, and
      // a change here has them do it again.
      'zone': tz.local.name,
      'agenda': _capped([
        for (final d in _engine.agenda(today).days)
          for (final r in d.rows)
            {
              ..._row(r.task),
              'on': r.day,
              if (r.kind == AgendaKindDto.deadline) 'deadline': true,
              'list': r.listName,
            },
      ]),
    };
  }

  static Map<String, Object?> _list(
    String id,
    String name,
    List<TaskNodeDto> open,
  ) => {
    'id': id,
    'name': name,
    ..._capped([
      for (final n in open) ...[
        {
          ..._row(n.task),
          // The first of its priority, in a list sorted by it.
          if (n.heading is HeadingDto_Priority) 'head': true,
        },
        for (final s in n.subtasks)
          if (!s.completed) {..._row(s), 'sub': true},
      ],
    ]),
  };

  static Map<String, Object?> _capped(List<Map<String, Object?>> rows) => {
    'rows': rows.length > maxWidgetRows ? rows.sublist(0, maxWidgetRows) : rows,
    if (rows.length > maxWidgetRows) 'more': true,
  };

  static Map<String, Object?> _row(TaskItemDto t) {
    final (String? day, int? at) = switch (t.when) {
      null => (null, null),
      WhenDto_AllDay(:final field0) => (field0, null),
      WhenDto_At(:final field0) => (
        todayYmd(DateTime.fromMillisecondsSinceEpoch(field0), tz.local),
        field0,
      ),
    };
    return {
      'id': t.id,
      // The occurrence, so that a second tap can't complete the next one.
      'key': reminderPayload(t.id, at ?? _noon(day ?? t.deadline)),
      'title': t.title,
      'day': ?day,
      'at': ?at,
      'due': ?t.deadline,
      if (t.overdue) 'late': true, // as 'zone'
      if (t.starred) 'star': true,
      if (t.repeat != null || t.repeatText != null) 'repeat': true,
      if (t.nag != null) 'nag': true,
      'priority': ?t.priority,
      if (t.tags.isNotEmpty) 'tags': t.tags,
    };
  }

  /// An instant on [day]; 0 without one (only the day is looked at, and only a
  /// repeat's).
  static int _noon(String? day) {
    final d = day == null ? null : DateTime.tryParse(day);
    return d == null
        ? 0
        : tz.TZDateTime(
            tz.local,
            d.year,
            d.month,
            d.day,
            12,
          ).millisecondsSinceEpoch;
  }
}
