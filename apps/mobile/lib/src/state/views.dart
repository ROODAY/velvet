import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../rust/api/types.dart';
import 'package:timezone/timezone.dart' as tz;

import '../util/date_labels.dart';
import 'clock.dart';

/// Holds the engine's view models for the UI, refetched when anything changes.
class ViewsController extends ChangeNotifier {
  final EngineApi _engine;
  final Clock _clock;
  late String today;
  List<ListSummaryDto> lists = const [];
  StarredViewDto starred = const StarredViewDto(
    sort: SortModeDto.starredRecently,
    open: [],
  );
  final Map<ListKeyDto, ListViewDto> _cache = {};
  AgendaViewDto? _agenda;

  /// The agenda, fetched when first read after each refresh.
  AgendaViewDto get agenda => _agenda ??= _engine.agenda(today);
  StreamSubscription<int>? _sub;
  StreamSubscription<void>? _zoneSub;
  Timer? _redraw;
  bool _disposed = false;

  ViewsController(this._engine, this._clock) {
    _load();
    _sub = _engine.changes().listen((_) => refresh());
    _armRedraw();
  }

  void _load() {
    // The zone DeviceTz keeps equal to the engine's, not the VM's local zone.
    today = todayYmd(_clock.now(), tz.local);
    lists = _engine.lists(today);
    starred = _engine.starred(today);
    _cache.clear();
    _agenda = null;
  }

  /// The list's view, cached until the next refresh.
  ListViewDto viewOf(ListKeyDto key) =>
      _cache[key] ??= _engine.listView(key, today);

  /// Refetches everything. Runs on every engine change, at local midnight,
  /// when a task's time passes and on resume.
  void refresh() {
    if (_disposed) return;
    _load();
    // Midnight is in the current zone, which may have just changed.
    _armRedraw();
    notifyListeners();
  }

  /// Refreshes (and so re-arms the timer) each time the device zone changes.
  void followZone(Stream<void> changed) {
    _zoneSub?.cancel();
    _zoneSub = changed.listen((_) => refresh());
  }

  void _armRedraw() {
    _redraw?.cancel();
    final now = tz.TZDateTime.fromMillisecondsSinceEpoch(
      tz.local,
      _clock.now().millisecondsSinceEpoch,
    );
    final midnight = tz.TZDateTime(tz.local, now.year, now.month, now.day + 1);
    var wait = midnight.difference(now);
    final change = _engine.nextChange();
    if (change != null) {
      // A little after, so the time has passed for the core's clock too.
      final until = Duration(
        milliseconds: change - now.millisecondsSinceEpoch + 20,
      );
      if (until < wait) wait = until;
    }
    _redraw = Timer(wait, refresh);
  }

  @override
  void dispose() {
    _disposed = true;
    _sub?.cancel();
    _zoneSub?.cancel();
    _redraw?.cancel();
    super.dispose();
  }
}
