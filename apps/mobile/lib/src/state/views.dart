import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../rust/api/types.dart';
import 'clock.dart';

/// Holds the engine's view models for the UI, refetched when anything changes.
class ViewsController extends ChangeNotifier {
  final EngineApi _engine;
  final Clock _clock;
  late String today;
  List<ListSummaryDto> lists = const [];
  List<TaskItemDto> starred = const [];
  final Map<ListKeyDto, ListViewDto> _cache = {};
  StreamSubscription<int>? _sub;
  Timer? _midnight;
  bool _disposed = false;

  ViewsController(this._engine, this._clock) {
    _load();
    _sub = _engine.changes().listen((_) => refresh());
    _armMidnight();
  }

  static String _ymd(DateTime t) =>
      '${t.year.toString().padLeft(4, '0')}-${t.month.toString().padLeft(2, '0')}-${t.day.toString().padLeft(2, '0')}';

  void _load() {
    today = _ymd(_clock.now().toLocal());
    lists = _engine.lists(today);
    starred = _engine.starred(today);
    _cache.clear();
  }

  /// The list's view, cached until the next refresh.
  ListViewDto viewOf(ListKeyDto key) =>
      _cache[key] ??= _engine.listView(key, today);

  /// Refetches everything. Runs on every engine change, at local midnight and
  /// on resume.
  void refresh() {
    if (_disposed) return;
    _load();
    notifyListeners();
  }

  void _armMidnight() {
    _midnight?.cancel();
    final now = _clock.now().toLocal();
    final next = DateTime(now.year, now.month, now.day + 1);
    _midnight = Timer(next.difference(now), () {
      refresh();
      _armMidnight();
    });
  }

  @override
  void dispose() {
    _disposed = true;
    _sub?.cancel();
    _midnight?.cancel();
    super.dispose();
  }
}
