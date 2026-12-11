import 'dart:async';

import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';

/// Scripted [EngineApi] for widget and unit tests. It computes nothing: tests
/// set the view models it returns, and read [calls] for what the UI asked.
class FakeEngineApi implements EngineApi {
  /// Every call as `name` or `name:arg`, in order.
  final List<String> calls = [];

  /// Every command passed to [exec].
  final List<CommandDto> commands = [];

  List<ListSummaryDto> listsResult = const [];
  final Map<ListKeyDto, ListViewDto> views = {};
  List<TaskItemDto> starredResult = const [];
  final Map<String, TaskItemDto> tasks = {};
  List<ReminderDto> remindersResult = const [];

  /// The window and all-day minutes of every [reminders] call.
  final List<({int from, int to, int? allDayMinutes})> reminderArgs = [];
  CommandOutputDto execResult = const CommandOutputDto.done();
  SyncResultDto syncResult = const SyncResultDto(changed: false);
  JoinCheckDto? joinCheckResult;

  /// Scripted results for the key helpers.
  String Function(String key) keyClientIdResult = (key) => 'client-of-$key';
  String generatedKey = 'prio1:generated';
  KeyInfoDto keyInfoResult = const KeyInfoDto(url: 'http://127.0.0.1:8080');

  /// Replaces [checkKey]'s answer; throw to reject a key.
  KeyInfoDto Function(String key)? checkKeyFn;

  /// Arguments of every [checkJoin] and [join] call.
  final List<({String server, String key, String? lastClientId})>
  checkJoinArgs = [];
  final List<
    ({String server, String key, String? lastClientId, JoinModeDto? mode})
  >
  joinArgs = [];

  /// The server of every [sync], [uploadToServer], [probeServer] and
  /// [checkMoved] call, in order.
  final List<String> syncServers = [];
  final List<String> uploadServers = [];
  final List<String> probedServers = [];
  final List<String> moveChecked = [];

  /// [probeServer]'s answer for a server (default: has data).
  ServerProbeDto Function(String server) probeResult = (_) =>
      ServerProbeDto.hasData;

  /// [checkMoved]'s answer for a server (default: no move). Throw to act as
  /// "couldn't ask".
  FutureOr<String?> Function(String server) checkMovedResult = (_) => null;

  /// [pendingUpload]'s answer.
  String? pendingUploadResult;

  /// Thrown by the next [uploadToServer] only.
  PrioException? failUploadNext;

  /// Thrown by the next [join] / [sync] only.
  PrioException? failJoinNext;

  /// When set, [join] and [sync] wait for it.
  Completer<void>? gate;
  PrioException? failSyncNext;

  /// When set, every [checkRepeat] throws it (the core's refusal).
  PrioException? checkRepeatError;

  /// When set, the next call to a Future method throws it.
  PrioException? failNext;

  /// Like [failNext] but any object, for non-PrioException failures.
  Object? failNextRaw;

  final StreamController<int> _changes = StreamController<int>.broadcast();

  /// Emits a revision to listeners of [changes].
  void emitChange(int revision) => _changes.add(revision);

  Future<T> _async<T>(String call, FutureOr<T> Function() result) async {
    calls.add(call);
    final raw = failNextRaw;
    if (raw != null) {
      failNextRaw = null;
      throw raw;
    }
    final f = failNext;
    if (f != null) {
      failNext = null;
      throw f;
    }
    return result();
  }

  @override
  Future<void> open(String dir, String tz) => _async('open', () {});

  @override
  Future<void> setTz(String tz) => _async('setTz:$tz', () {});

  @override
  Future<CommandOutputDto> exec(CommandDto cmd) {
    commands.add(cmd);
    return _async('exec', () => execResult);
  }

  @override
  List<ListSummaryDto> lists(String today) {
    calls.add('lists:$today');
    return listsResult;
  }

  @override
  ListViewDto listView(ListKeyDto key, String today) {
    calls.add('listView:$today');
    final v = views[key];
    if (v == null) {
      throw const PrioException('not_found', 'no scripted view');
    }
    return v;
  }

  @override
  List<TaskItemDto> starred(String today) {
    calls.add('starred:$today');
    return starredResult;
  }

  @override
  TaskItemDto? task(String id) {
    calls.add('task:$id');
    return tasks[id];
  }

  @override
  List<ReminderDto> reminders(int fromMs, int toMs, int? allDayMinutes) {
    calls.add('reminders:$fromMs-$toMs');
    reminderArgs.add((from: fromMs, to: toMs, allDayMinutes: allDayMinutes));
    return remindersResult;
  }

  @override
  Stream<int> changes() {
    calls.add('changes');
    return _changes.stream;
  }

  @override
  Future<SyncResultDto> sync(String server, String key) {
    syncServers.add(server);
    return _async('sync', () async {
      await gate?.future;
      final f = failSyncNext;
      if (f != null) {
        failSyncNext = null;
        throw f;
      }
      return syncResult;
    });
  }

  @override
  Future<JoinCheckDto> checkJoin(
    String server,
    String key,
    String? lastClientId,
  ) {
    checkJoinArgs.add((server: server, key: key, lastClientId: lastClientId));
    return _async('checkJoin', () => joinCheckResult!);
  }

  @override
  Future<SyncResultDto> join(
    String server,
    String key,
    String? lastClientId,
    JoinModeDto? mode,
  ) {
    joinArgs.add((
      server: server,
      key: key,
      lastClientId: lastClientId,
      mode: mode,
    ));
    return _async('join', () async {
      await gate?.future;
      final f = failJoinNext;
      if (f != null) {
        failJoinNext = null;
        throw f;
      }
      return syncResult;
    });
  }

  @override
  Future<SyncResultDto> uploadToServer(String server, String key) {
    uploadServers.add(server);
    return _async('uploadToServer', () async {
      await gate?.future;
      final f = failUploadNext;
      if (f != null) {
        failUploadNext = null;
        throw f;
      }
      return syncResult;
    });
  }

  @override
  Future<String?> pendingUpload() =>
      _async('pendingUpload', () => pendingUploadResult);

  /// Like the core: trims, drops a trailing `/`, needs http(s) and a host.
  @override
  String normalizeServer(String url) {
    calls.add('normalizeServer');
    final u = url.trim().replaceFirst(RegExp(r'/+$'), '');
    final m = RegExp(r'^(https?)://([^/]+)').firstMatch(u);
    if (m == null) {
      throw const PrioException(
        'invalid_input',
        'invalid input: invalid server URL: must start with http:// or '
            'https://',
      );
    }
    return u;
  }

  @override
  Future<ServerProbeDto> probeServer(String server, String clientId) {
    probedServers.add(server);
    return _async('probeServer', () => probeResult(server));
  }

  @override
  Future<String?> checkMoved(String server, String clientId) {
    moveChecked.add(server);
    return _async('checkMoved', () => checkMovedResult(server));
  }

  @override
  String keyClientId(String key) {
    calls.add('keyClientId');
    return keyClientIdResult(key);
  }

  @override
  String generateKey(String url) {
    calls.add('generateKey:$url');
    return generatedKey;
  }

  @override
  KeyInfoDto checkKey(String key) {
    calls.add('checkKey');
    return checkKeyFn?.call(key) ?? keyInfoResult;
  }

  @override
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline) {
    calls.add('checkRepeat');
    final e = checkRepeatError;
    if (e != null) throw e;
  }
}
