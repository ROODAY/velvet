import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../util/bounded.dart';
import 'clock.dart';
import 'key_store.dart';
import 'settings.dart';

enum SyncStatus { local, idle, syncing, offline, rejected, error }

class SyncController extends ChangeNotifier {
  final EngineApi _engine;
  final AppSettings _settings;
  final KeyStore _keys;
  final Clock _clock;
  final Duration debounce;
  final Duration interval;

  /// A sync running longer than this is given up on (the HTTP calls end on
  /// their own within about 70 s; this only guards a wedged engine).
  final Duration syncLimit;

  SyncStatus status;
  DateTime? lastSynced;

  final StreamController<void> _synced = StreamController<void>.broadcast();
  Timer? _debounceTimer;
  Timer? _intervalTimer;
  Future<void>? _inFlight;
  int _holds = 0;
  bool _pending = false;
  bool _disposed = false;
  int _runId = 0;

  SyncController(
    this._engine,
    this._settings,
    this._keys,
    this._clock, {
    this.debounce = const Duration(seconds: 2),
    this.interval = const Duration(seconds: 60),
    this.syncLimit = const Duration(minutes: 3),
  }) : status = _settings.mode == DeviceMode.synced
           ? SyncStatus.idle
           : SyncStatus.local {
    _settings.addListener(_modeChanged);
  }

  /// Emits after any sync that changed the engine.
  Stream<void> get synced => _synced.stream;

  bool get _isSynced => _settings.mode == DeviceMode.synced;

  void _modeChanged() {
    if (!_isSynced) {
      _setStatus(SyncStatus.local);
    } else if (status == SyncStatus.local) {
      _setStatus(SyncStatus.idle);
    }
  }

  void _setStatus(SyncStatus s) {
    if (_disposed || s == status) return;
    status = s;
    notifyListeners();
  }

  /// Runs one sync now. Returns when it is done. Does nothing in local mode or
  /// during a join; a request that arrives during a sync is run after it.
  Future<void> syncNow({String reason = 'manual'}) async {
    if (!_isSynced) {
      _setStatus(SyncStatus.local);
      return;
    }
    if (_holds > 0) {
      _pending = true;
      return;
    }
    final running = _inFlight;
    if (running != null) {
      _pending = true;
      return running;
    }
    final run = _run();
    _inFlight = run;
    try {
      await run;
    } finally {
      _inFlight = null;
    }
    if (_pending && _holds == 0 && !_disposed) {
      _pending = false;
      await syncNow(reason: 'queued');
    }
  }

  Future<void> _run() async {
    final token = ++_runId;
    try {
      await bounded('sync', _runOnce(token), syncLimit);
    } on TimeoutException {
      // Not reaching the server in time is being offline, not an error. The
      // run is abandoned: whatever it does later is ignored.
      if (token == _runId) {
        _runId++;
        _setStatus(SyncStatus.offline);
      }
    }
  }

  /// A run's token is current until a newer run starts or it is abandoned.
  bool _current(int token) => token == _runId;

  Future<void> _runOnce(int token) async {
    try {
      final key = await _keys.read();
      if (!_current(token)) return;
      if (key == null) {
        _setStatus(SyncStatus.error);
        return;
      }
      _setStatus(SyncStatus.syncing);
      final result = await _engine.sync(key);
      if (!_current(token)) return;
      lastSynced = _clock.now();
      try {
        final id = _engine.keyClientId(key);
        if (_settings.lastClientId != id) _settings.lastClientId = id;
      } on Object {
        // Leave lastClientId as it was.
      }
      _setStatus(SyncStatus.idle);
      if (result.changed && !_synced.isClosed) _synced.add(null);
    } on PrioException catch (e) {
      if (!_current(token)) return;
      _setStatus(switch (e.kind) {
        // Never an error to the person: offline, last synced unchanged.
        'sync_unreachable' => SyncStatus.offline,
        // Until they get statuses of their own.
        'sync_rejected' ||
        'unknown_account' ||
        'history_mismatch' => SyncStatus.rejected,
        _ => SyncStatus.error,
      });
    } on TimeoutException {
      if (_current(token)) _setStatus(SyncStatus.offline);
    } on IOException {
      // A socket or other connectivity failure.
      if (_current(token)) _setStatus(SyncStatus.offline);
    } on Object {
      // Anything else (e.g. a secure-storage platform error). The error text
      // is dropped on purpose: it could carry the key.
      if (_current(token)) _setStatus(SyncStatus.error);
    }
  }

  /// Call after every local edit. Syncs once the edits stop for [debounce].
  void onLocalEdit() {
    if (!_isSynced) return;
    _debounceTimer?.cancel();
    _debounceTimer = Timer(debounce, () => syncNow(reason: 'edit'));
  }

  void onResume() {
    _intervalTimer?.cancel();
    _intervalTimer = Timer.periodic(
      interval,
      (_) => syncNow(reason: 'interval'),
    );
    syncNow(reason: 'resume');
  }

  void onPause() {
    _intervalTimer?.cancel();
    _intervalTimer = null;
  }

  /// Runs [body] with no sync starting. A sync in flight finishes first. An
  /// edit made meanwhile is synced when the hold ends.
  Future<void> holdForJoin(Future<void> Function() body) async {
    _holds++;
    try {
      final running = _inFlight;
      if (running != null) await running;
      await body();
    } finally {
      _holds--;
    }
    if (_holds == 0 && _pending && !_disposed) {
      _pending = false;
      unawaited(syncNow(reason: 'after-join'));
    }
  }

  /// Holds syncing, like [holdForJoin] but for a caller that decides when to
  /// stop (the Undo snackbar: the core's undo only reverts what has not been
  /// synced yet). Call the returned function to release; it is safe to call
  /// twice. A sync requested meanwhile runs once when the last hold ends.
  VoidCallback hold() {
    _holds++;
    var released = false;
    return () {
      if (released) return;
      released = true;
      _holds--;
      if (_holds == 0 && _pending && !_disposed) {
        _pending = false;
        unawaited(syncNow(reason: 'after-hold'));
      }
    };
  }

  @override
  void dispose() {
    _disposed = true;
    _settings.removeListener(_modeChanged);
    _debounceTimer?.cancel();
    _intervalTimer?.cancel();
    _synced.close();
    super.dispose();
  }
}
