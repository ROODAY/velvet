import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api/engine.dart' as rust;
import '../rust/api/keys.dart' as keys;
import '../rust/api/policy.dart' as policy;
import '../rust/api/types.dart';
import '../rust/frb_generated.dart';

/// An error from the Rust core. Match on [kind], never on [message].
class PrioException implements Exception {
  final String kind;
  final String message;

  const PrioException(this.kind, this.message);

  @override
  String toString() => 'PrioException($kind): $message';
}

/// The engine as the UI sees it. It computes nothing itself: every view model
/// comes from the Rust core.
abstract class EngineApi {
  Future<void> open(String dir, String tz);
  Future<void> setTz(String tz);
  Future<CommandOutputDto> exec(CommandDto cmd);
  List<ListSummaryDto> lists(String today);
  ListViewDto listView(ListKeyDto key, String today);
  List<TaskItemDto> starred(String today);
  TaskItemDto? task(String id);
  List<ReminderDto> reminders(int fromMs, int toMs, int? allDayMinutes);

  /// A broadcast stream of engine revisions, one per change.
  Stream<int> changes();

  /// Syncs [key]'s account with [server] (the device's server setting; the
  /// key's own URL is not used).
  Future<SyncResultDto> sync(String server, String key);
  Future<JoinCheckDto> checkJoin(
    String server,
    String key,
    String? lastClientId,
  );

  /// With [lastClientId] equal to the key's account and a [mode], runs that
  /// mode: the recovery after `history_mismatch`.
  Future<SyncResultDto> join(
    String server,
    String key,
    String? lastClientId,
    JoinModeDto? mode,
  );

  /// Uploads this device's tasks to [server], which must have no data for
  /// the account; the core probes and refuses otherwise (`invalid_input`,
  /// or `sync_unreachable` / `sync_rejected` for those answers).
  Future<SyncResultDto> uploadToServer(String server, String key);

  /// The server an unfinished [uploadToServer] is for, or null. The core
  /// keeps it: while set, syncs and joins to it retry the upload, and to any
  /// other server fail with `upload_pending` (except a keep-remote join).
  Future<String?> pendingUpload();

  /// The canonical form of a server URL. Throws [PrioException]
  /// (`invalid_input`) with the reason.
  String normalizeServer(String url);

  /// What [server] holds for the account [clientId], without its secret.
  Future<ServerProbeDto> probeServer(String server, String clientId);

  /// The server's new address when [server] answers with a move to a server
  /// that has the account's data, else null. Throws when it couldn't ask:
  /// treat that as no move.
  Future<String?> checkMoved(String server, String clientId);

  /// The account's client id (uuid) for a sync key.
  String keyClientId(String key);

  /// A new sync key for the server at [url].
  String generateKey(String url);

  /// Validates [key]; reveals the server URL only.
  KeyInfoDto checkKey(String key);

  /// Asks the core whether saving [rule] on a task with [when] and [deadline]
  /// would be accepted. Throws [PrioException] with the core's message if not.
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline);
}

Future<void>? _rustInit;

// A load that failed after the bridge took its state (a failing Rust
// initialiser) leaves it initialised: a second `RustLib.init` would throw
// "twice", so the retry accepts that state.
//
// On iOS the static library is linked into the rust_builder pod's framework,
// which is named after the pod (rust_lib_prio), not after the crate
// (prio_mobile) that the bridge's default loader looks for.
Future<void> _loadRust(ExternalLibrary? l) => RustLib.instance.initialized
    ? Future<void>.value()
    : RustLib.init(
        externalLibrary:
            l ??
            (Platform.isIOS
                ? ExternalLibrary.open('rust_lib_prio.framework/rust_lib_prio')
                : null),
      );

/// Loads the Rust library once per isolate. [externalLibrary] is for host
/// tests only.
///
/// A failed load is not kept, so a retry (the boot screen's "Try again") loads
/// again. [load] is for tests.
Future<void> initRust({
  ExternalLibrary? externalLibrary,
  @visibleForTesting Future<void> Function(ExternalLibrary?)? load,
}) {
  final existing = _rustInit;
  if (existing != null) return existing;
  final run = (load ?? _loadRust)(externalLibrary);
  _rustInit = run;
  // Reset on failure only if this is still the cached attempt.
  run.catchError((Object _) {
    if (identical(_rustInit, run)) _rustInit = null;
  });
  return run;
}

/// Runs [f], turning a [BridgeError] into a [PrioException].
T _guard<T>(T Function() f) {
  try {
    return f();
  } on BridgeError catch (e) {
    throw PrioException(e.kind, e.message);
  }
}

Future<T> _guardAsync<T>(Future<T> Function() f) async {
  try {
    return await f();
  } on BridgeError catch (e) {
    throw PrioException(e.kind, e.message);
  }
}

class RustEngineApi implements EngineApi {
  StreamController<int>? _changes;
  StreamSubscription<BigInt>? _source;

  @override
  Future<void> open(String dir, String tz) =>
      _guardAsync(() => rust.openEngine(dir: dir, tz: tz));

  @override
  Future<void> setTz(String tz) => _guardAsync(() => rust.setTz(tz: tz));

  @override
  Future<CommandOutputDto> exec(CommandDto cmd) =>
      _guardAsync(() => rust.exec(cmd: cmd));

  @override
  List<ListSummaryDto> lists(String today) =>
      _guard(() => rust.lists(today: today));

  @override
  ListViewDto listView(ListKeyDto key, String today) =>
      _guard(() => rust.listView(key: key, today: today));

  @override
  List<TaskItemDto> starred(String today) =>
      _guard(() => rust.starred(today: today));

  @override
  TaskItemDto? task(String id) => _guard(() => rust.task(id: id));

  @override
  List<ReminderDto> reminders(int fromMs, int toMs, int? allDayMinutes) =>
      _guard(
        () => rust.reminders(
          fromMs: fromMs,
          toMs: toMs,
          allDayMinutes: allDayMinutes,
        ),
      );

  /// One native subscription per [RustEngineApi], shared by all listeners.
  /// Needs the engine open; if it was not, the error reaches the listeners
  /// and the next call subscribes again.
  @override
  Stream<int> changes() {
    final existing = _changes;
    if (existing != null && _source != null) return existing.stream;
    final controller = _changes ??= StreamController<int>.broadcast();
    _source = rust.watchChanges().listen(
      (rev) => controller.add(rev.toInt()),
      onError: (Object e, StackTrace st) {
        _source = null;
        controller.addError(
          e is BridgeError ? PrioException(e.kind, e.message) : e,
          st,
        );
      },
      onDone: () => _source = null,
    );
    return controller.stream;
  }

  @override
  Future<SyncResultDto> sync(String server, String key) =>
      _guardAsync(() => rust.sync_(server: server, key: key));

  @override
  Future<JoinCheckDto> checkJoin(
    String server,
    String key,
    String? lastClientId,
  ) => _guardAsync(
    () => rust.checkJoin(server: server, key: key, lastClientId: lastClientId),
  );

  @override
  Future<SyncResultDto> join(
    String server,
    String key,
    String? lastClientId,
    JoinModeDto? mode,
  ) => _guardAsync(
    () => rust.join(
      server: server,
      key: key,
      lastClientId: lastClientId,
      mode: mode,
    ),
  );

  @override
  Future<SyncResultDto> uploadToServer(String server, String key) =>
      _guardAsync(() => rust.uploadToServer(server: server, key: key));

  @override
  Future<String?> pendingUpload() => _guardAsync(rust.pendingUpload);

  @override
  String normalizeServer(String url) =>
      _guard(() => keys.normalizeServer(url: url));

  @override
  Future<ServerProbeDto> probeServer(String server, String clientId) =>
      _guardAsync(() => keys.probeServer(server: server, clientId: clientId));

  @override
  Future<String?> checkMoved(String server, String clientId) =>
      _guardAsync(() => keys.checkMoved(server: server, clientId: clientId));

  @override
  String keyClientId(String key) => _guard(() => keys.keyClientId(key: key));

  @override
  String generateKey(String url) => _guard(() => keys.generateKey(url: url));

  @override
  KeyInfoDto checkKey(String key) => _guard(() => keys.checkKey(key: key));

  @override
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline) =>
      _guard(
        () => policy.checkRepeat(rule: rule, when: when, deadline: deadline),
      );
}
