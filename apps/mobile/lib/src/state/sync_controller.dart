import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../rust/api/types.dart';
import '../util/bounded.dart';
import '../util/join_link.dart';
import 'clock.dart';
import 'key_store.dart';
import 'settings.dart';

enum SyncStatus {
  local,
  idle,
  syncing,
  offline,
  rejected,
  unknownAccount,
  historyMismatch,
  uploadPending,
  error,
}

/// The words for the two statuses, also the web's.
const unknownAccountText = "This server doesn't have your account";
const historyMismatchText =
    "This server's tasks don't match this device's. Choose which to keep.";

/// The words for `upload_pending`: an upload to [server] hasn't finished,
/// so this device syncs nowhere else until it does (also the web's).
String uploadPendingText(String? server) =>
    "This device's upload to ${server == null ? 'another server' : hostOf(server)} "
    "hasn't finished. Retry it, or use the server's tasks.";

/// How often the server is asked whether it moved, besides after a sync
/// error.
const moveCheckEvery = Duration(days: 1);

/// Whether the daily move check is due (never done, over a day ago, or in
/// the future: the clock moved back).
bool moveCheckDue(AppSettings settings, DateTime now) {
  final last = settings.lastMoveCheck;
  if (last == null) return true;
  final at = DateTime.fromMillisecondsSinceEpoch(last);
  return at.isAfter(now) || now.difference(at) >= moveCheckEvery;
}

/// Asks the stored server whether it moved. On a move, saves the new server
/// and the one-time notice, and returns the new server. A check that threw
/// is no move, and is not counted as done. (The bridge answers `null`, not an
/// error, for an unreachable server: [syncWithServer] clears the mark when
/// the sync that follows fails.)
Future<String?> followServerMove(
  EngineApi engine,
  AppSettings settings,
  String key,
  DateTime now,
) async {
  final server = settings.serverUrl;
  if (server == null) return null;
  final String? found;
  try {
    found = await engine.checkMoved(server, engine.keyClientId(key));
  } on Object {
    return null;
  }
  settings.lastMoveCheck = now.millisecondsSinceEpoch;
  if (found == null || found == server) return null;
  settings.serverUrl = found;
  settings.movedNotice = hostOf(found);
  return found;
}

/// Syncs [key] with the stored server: first the move check when it is due,
/// and again right after a sync error (a move found then is synced to at
/// once). Returns null without a server. Throws the sync's own error; the
/// move check's failures never replace it. With an upload pending, retries
/// only that upload.
Future<SyncResultDto?> syncWithServer(
  EngineApi engine,
  AppSettings settings,
  String key,
  DateTime now,
) async {
  var server = settings.serverUrl;
  if (server == null) return null;
  if (settings.pendingUpload) {
    // An unfinished upload: retry it, only to the server it was for. The
    // core refuses if that server now has data; that is the error to show.
    final out = await engine.uploadToServer(server, key);
    settings.pendingUpload = false;
    return out;
  }
  if (moveCheckDue(settings, now)) {
    server = await followServerMove(engine, settings, key, now) ?? server;
  }
  try {
    return await engine.sync(server, key);
  } on Object {
    final moved = await followServerMove(engine, settings, key, now);
    if (moved == null) {
      // The bridge answers "no move" for an unreachable server, so a check
      // beside a failed sync isn't counted as done: ask again next time.
      settings.lastMoveCheck = null;
      rethrow;
    }
    try {
      return await engine.sync(moved, key);
    } on Object {
      settings.lastMoveCheck = null;
      rethrow;
    }
  }
}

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

  /// Set by a `history_mismatch` or `upload_pending` and kept while a later
  /// sync runs (its status flips to syncing for a moment), so the offer and
  /// its confirmation stay up. Ended by any other outcome.
  bool _mismatch = false;

  /// With `upload_pending`: the server the core's unfinished upload is for.
  String? _unfinishedUpload;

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

  static SyncStatus statusFor(String kind) => switch (kind) {
    // Never an error to the person: offline, last synced unchanged.
    'sync_unreachable' => SyncStatus.offline,
    'sync_rejected' => SyncStatus.rejected,
    'unknown_account' => SyncStatus.unknownAccount,
    'history_mismatch' => SyncStatus.historyMismatch,
    'upload_pending' => SyncStatus.uploadPending,
    _ => SyncStatus.error,
  };

  /// Reads the key; null when there is none or the store fails. The key
  /// never leaves this class.
  Future<String?> _key() async {
    try {
      return await _keys.read();
    } on Object {
      return null;
    }
  }

  /// What [server] holds for this device's account (the Change dialog's
  /// Check).
  Future<ServerProbeDto> probe(String server) async {
    final key = await _key();
    if (key == null) throw const PrioException('storage', 'no sync key');
    return _engine.probeServer(server, _engine.keyClientId(key));
  }

  /// The server an unfinished upload is for, if any.
  String? get pendingUploadTo =>
      _settings.pendingUpload ? _settings.serverUrl : null;

  /// Saves [server] (normalized, and checked to have the account's data)
  /// and syncs there.
  Future<void> setServer(String server) async {
    _settings.pendingUpload = false;
    _settings.serverUrl = server;
    _settings.lastMoveCheck = null;
    await syncNow(reason: 'server');
  }

  /// Uploads this device's tasks to [server], which has no data for the
  /// account. The server and a pending-upload marker are saved first: the
  /// core rebuilds this replica before it sends anything, so if the upload
  /// fails, later syncs (here or in the background) retry it to [server]
  /// and never sync the rebuilt replica to the old one. Throws
  /// [PrioException].
  Future<void> uploadTo(String server) => _rejoin((key) {
    _settings.serverUrl = server;
    _settings.lastMoveCheck = null;
    _settings.pendingUpload = true;
    return _engine.uploadToServer(server, key);
  }, then: () => _settings.pendingUpload = false);

  /// The history-mismatch recovery: rejoins the stored key's account on the
  /// stored server with [mode]. Throws [PrioException]; the offer stays.
  Future<void> resolveMismatch(JoinModeDto mode) async {
    final server = _settings.serverUrl;
    if (server == null) throw const PrioException('storage', 'no server');
    await _rejoin(
      (key) => _engine.join(server, key, _engine.keyClientId(key), mode),
    );
  }

  Future<void> _rejoin(
    Future<SyncResultDto> Function(String key) run, {
    void Function()? then,
  }) async {
    final key = await _key();
    if (key == null) throw const PrioException('storage', 'no sync key');
    late SyncResultDto result;
    await holdForJoin(() async {
      result = await run(key);
      then?.call();
    });
    lastSynced = _clock.now();
    _setStatus(SyncStatus.idle);
    if (result.changed && !_synced.isClosed) _synced.add(null);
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
      if (_settings.serverUrl == null) {
        _setStatus(SyncStatus.error);
        return;
      }
      _setStatus(SyncStatus.syncing);
      final result = await syncWithServer(
        _engine,
        _settings,
        key,
        _clock.now(),
      );
      if (!_current(token)) return;
      if (result == null) {
        _setStatus(SyncStatus.error);
        return;
      }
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
      final status = statusFor(e.kind);
      if (status == SyncStatus.uploadPending) {
        String? to;
        try {
          to = await _engine.pendingUpload();
        } on Object {
          to = null;
        }
        if (!_current(token)) return;
        _unfinishedUpload = to;
        // A status that is already uploadPending doesn't notify by itself.
        if (status == this.status) notifyListeners();
      }
      _setStatus(status);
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
