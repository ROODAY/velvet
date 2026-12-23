import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../rust/api/types.dart';
import 'package:timezone/timezone.dart' as tz;

import '../util/date_labels.dart';
import 'clock.dart';

/// A tag renamed to [to] here on every task ([merged]: another tag had the name
/// already), or deleted (null); or that [undone].
class TagChange {
  const TagChange(
    this.tag,
    this.to, {
    this.merged = false,
    this.undone = false,
  });

  final String tag;
  final String? to;
  final bool merged;
  final bool undone;

  TagChange undo() => TagChange(tag, to, merged: merged, undone: true);

  /// What becomes of [name] in a set of tags kept by an open page; null when it
  /// goes. An undone merge can't tell the two tags apart: [to] stays.
  String? follow(String name) {
    if (!undone) return name == tag ? to : name;
    return !merged && name == to ? tag : name;
  }
}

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

  final _tagChanges = StreamController<TagChange>.broadcast(sync: true);

  /// The tags renamed and deleted here, once the views have them: an open
  /// filter or task follows.
  Stream<TagChange> get tagChanges => _tagChanges.stream;

  void tagChanged(TagChange change) {
    if (!_disposed) _tagChanges.add(change);
  }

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
    _tagChanges.close();
    super.dispose();
  }
}
