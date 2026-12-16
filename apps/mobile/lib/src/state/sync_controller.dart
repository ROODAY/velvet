import 'dart:async';

import 'package:flutter/foundation.dart';

import '../account/session_sync.dart';
import '../core/engine.dart';
import '../util/bounded.dart';
import '../util/host.dart';
import 'clock.dart';
import 'secret_store.dart';
import 'settings.dart';

export '../account/session_sync.dart' show SyncStatus, KeySettled;

/// The words for the two statuses, also the web's.
const unknownAccountText = "This server doesn't have your account";
const historyMismatchText =
    "This server's tasks don't match this device's. Choose which to keep.";

/// The words for `upload_pending`: an upload to [server] hasn't finished,
/// so this device syncs nowhere else until it does (also the web's).
String uploadPendingText(String? server) =>
    "This device's upload to ${server == null ? 'another server' : hostOf(server)} "
    "hasn't finished. Retry it, or use the server's tasks.";

class SyncController extends ChangeNotifier {
  final EngineApi _engine;
  final AppSettings _settings;
  final SecretStore _secrets;
  final Clock _clock;
  final Duration debounce;
  final Duration interval;

  /// How long after a resume sync that found no server the one retry runs.
  final Duration resumeRetry;

  /// A sync running longer than this is given up on (the HTTP calls end on
  /// their own within about 70 s; this only guards a wedged engine).
  final Duration syncLimit;

  SyncStatus status;
  DateTime? lastSynced;

  /// Set by a `history_mismatch` or `upload_pending` and kept while a later
  /// sync runs (its status flips to syncing for a moment), so the offer and
  /// its confirmation stay up. Ended by any other outcome.
  bool _mismatch = false;

  /// With `upload_pending`: the server the core's unfinished upload is for.
  String? _unfinishedUpload;

  /// What the last attempt's adopted key added, and how a pending key
  /// settled: each told once (the snackbar), see [takeApplied].
  Replayed? _replayed;
  KeySettled? _keySettled;

  /// How many times a sync settled this device's pending key, and how the
  /// last one did: read without taking, for a screen that only needs to know
  /// it happened (the app's notice takes [takeKeySettled]).
  int keySettles = 0;
  KeySettled? lastKeySettled;

  final StreamController<void> _synced = StreamController<void>.broadcast();
  Timer? _debounceTimer;
  Timer? _intervalTimer;
  Timer? _retryTimer;
  Future<void>? _inFlight;
  int _holds = 0;
  bool _pending = false;
  bool _disposed = false;
  int _runId = 0;

  SyncController(
    this._engine,
    this._settings,
    this._secrets,
    this._clock, {
    this.debounce = const Duration(seconds: 2),
    this.interval = const Duration(seconds: 60),
    this.resumeRetry = const Duration(seconds: 5),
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
    if (s != SyncStatus.syncing) {
      _mismatch =
          s == SyncStatus.historyMismatch || s == SyncStatus.uploadPending;
      if (s != SyncStatus.uploadPending) _unfinishedUpload = null;
    }
    notifyListeners();
  }

  /// Whether to offer "Use the server's tasks" and "Merge" (or, with
  /// [unfinishedUploadTo], the upload's retry in place of "Merge").
  bool get mismatchOffer => _mismatch;

  /// After `upload_pending`: the server the unfinished upload is for, where
  /// the offer retries it. Null otherwise.
  String? get unfinishedUploadTo => _mismatch ? _unfinishedUpload : null;

  /// The host the server moved to, once: the next call returns null.
  String? takeMovedNotice() {
    final host = _settings.movedNotice;
    if (host != null) _settings.movedNotice = null;
    return host;
  }

  /// What an adopted key's rejoin did with this device's changes (when there
  /// were any), once: the next call returns null.
  Replayed? takeReplayed() {
    final r = _replayed;
    _replayed = null;
    return r;
  }

  /// How this device's pending key settled in the last sync, once: the next
  /// call returns null.
  KeySettled? takeKeySettled() {
    final k = _keySettled;
    _keySettled = null;
    return k;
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
    final Attempt a;
    try {
      a = await syncAttempt(
        SessionDeps(
          engine: _engine,
          settings: _settings,
          secrets: _secrets,
          clock: _clock,
          started: () {
            if (_current(token)) _setStatus(SyncStatus.syncing);
          },
        ),
      );
    } on Object {
      // syncAttempt never throws; this only guards a bug. The error text is
      // dropped on purpose: it could carry a secret.
      if (_current(token)) _setStatus(SyncStatus.error);
      return;
    }
    if (!_current(token)) return;
    if (a.synced) lastSynced = _clock.now();
    var tell = false;
    if (a.applied > 0 || a.leftOut > 0) {
      _replayed = (applied: a.applied, leftOut: a.leftOut);
      tell = true;
    }
    if (a.keySettled != null) {
      _keySettled = a.keySettled;
      keySettles++;
      lastKeySettled = a.keySettled;
      tell = true;
    }
    if (a.status == SyncStatus.uploadPending) {
      _unfinishedUpload = a.pendingUpload;
      // A status that is already uploadPending doesn't notify by itself.
      if (a.status == status) tell = true;
    }
    final before = status;
    _setStatus(a.status);
    if (tell && before == status && !_disposed) notifyListeners();
    if (a.changed && !_synced.isClosed) _synced.add(null);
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
    _retryTimer?.cancel();
    unawaited(syncNow(reason: 'resume').then((_) => _retryResume()));
  }

  /// A resume often finds the network not up yet (the radio wakes with the
  /// screen). One more try a few seconds later; the retry's own outcome is
  /// not retried, and a pause or dispose in between cancels it.
  void _retryResume() {
    if (_disposed || _intervalTimer == null) return;
    if (status != SyncStatus.offline) return;
    _retryTimer?.cancel();
    _retryTimer = Timer(resumeRetry, () => syncNow(reason: 'resume-retry'));
  }

  void onPause() {
    _intervalTimer?.cancel();
    _intervalTimer = null;
    _retryTimer?.cancel();
    _retryTimer = null;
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
    _retryTimer?.cancel();
    _synced.close();
    super.dispose();
  }
}
