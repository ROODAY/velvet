import 'dart:async';

import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';

/// One call to an account or session method of [FakeEngineApi]: the
/// method's name, the server it went to, the session config's client id
/// (for the methods that take one), and its other arguments by name.
/// Compare tokens and keys by equality only.
class FakeCall {
  final String method;
  final String? server;
  final String? clientId;
  final Map<String, Object?> args;

  const FakeCall(
    this.method, {
    this.server,
    this.clientId,
    this.args = const {},
  });

  @override
  String toString() =>
      'FakeCall($method, server: $server, clientId: $clientId)';
}

/// Scripted [EngineApi] for widget and unit tests. It computes nothing: tests
/// set the view models it returns, and read [calls] for what the UI asked.
///
/// The account and session methods answer from a queue per method: [answer]
/// adds a result (or a function of the call that returns one), [fail] adds
/// an error to throw. An empty queue gives the method's default. Each such
/// call is also in [accountCalls].
class FakeEngineApi implements EngineApi {
  /// Every call as `name` or `name:arg`, in order.
  final List<String> calls = [];

  /// Every command passed to [exec].
  final List<CommandDto> commands = [];

  List<ListSummaryDto> listsResult = const [];
  final Map<ListKeyDto, ListViewDto> views = {};

  /// Starred's tasks, as nodes in [starredSort] without headings; or the
  /// whole view, [starredView], when set.
  List<TaskItemDto> starredResult = const [];
  SortModeDto starredSort = SortModeDto.starredRecently;
  StarredViewDto? starredView;
  final Map<String, TaskItemDto> tasks = {};
  List<ReminderDto> remindersResult = const [];
  List<NagDto> nagsResult = [];

  /// The window and all-day minutes of every [reminders] call.
  final List<({int from, int to, int? allDayMinutes})> reminderArgs = [];
  CommandOutputDto execResult = const CommandOutputDto.done();
  SyncResultDto syncResult = const SyncResultDto(
    changed: false,
    putBack: 0,
    leftOut: 0,
  );
  JoinCheckDto? joinCheckResult;

  /// [pendingUpload]'s answer.
  String? pendingUploadResult;

  /// When set, [syncSession], [joinSession] and [uploadSession] wait for it.
  Completer<void>? gate;

  /// When set, the commands sent from then on wait for it.
  Completer<void>? execGate;

  /// When set, every [checkRepeat] throws it (the core's refusal).
  VelvetException? checkRepeatError;

  /// When set, the next call to a Future method throws it.
  VelvetException? failNext;

  /// When set and it returns an exception for a command, [exec] throws it.
  VelvetException? Function(CommandDto cmd)? refuseCommand;

  /// Like [failNext] but any object, for non-VelvetException failures.
  Object? failNextRaw;

  final StreamController<int> _changes = StreamController<int>.broadcast();

  /// Every account and session call, in order.
  final List<FakeCall> accountCalls = [];

  final Map<String, List<Object? Function(FakeCall)>> _queues = {};

  /// Queues [result] as [method]'s next answer. A function of a [FakeCall]
  /// is called with the call.
  void answer(String method, Object? result) {
    final Object? Function(FakeCall) f = result is Object? Function(FakeCall)
        ? result
        : (_) => result;
    (_queues[method] ??= []).add(f);
  }

  /// Queues [error] to be thrown by [method]'s next call.
  void fail(String method, Object error) =>
      (_queues[method] ??= []).add((_) => throw error);

  /// The calls to [method].
  List<FakeCall> callsTo(String method) =>
      accountCalls.where((c) => c.method == method).toList();

  /// Records the call and returns the next queued answer, or [fallback]'s.
  T _next<T>(FakeCall call, T Function() fallback) {
    calls.add(call.method);
    accountCalls.add(call);
    final q = _queues[call.method];
    if (q == null || q.isEmpty) return fallback();
    return q.removeAt(0)(call) as T;
  }

  Future<T> _nextAsync<T>(FakeCall call, FutureOr<T> Function() fallback) {
    accountCalls.add(call);
    return _async(call.method, () async {
      final q = _queues[call.method];
      if (q == null || q.isEmpty) return fallback();
      return await (q.removeAt(0)(call) as FutureOr<T>);
    });
  }

  FakeCall _cfgCall(
    String method,
    SessionConfigDto cfg, [
    Map<String, Object?> args = const {},
  ]) => FakeCall(
    method,
    server: cfg.server,
    clientId: cfg.clientId,
    args: {'cfg': cfg, ...args},
  );

  /// The defaults of the account and session methods.
  SignedInDto signedInResult = const SignedInDto(
    token: 'fake-token',
    clientId: 'fake-client',
    keyFormat: 2,
  );
  ServerInfoDto serverInfoResult = const ServerInfoDto(
    signup: 'open',
    smtp: false,
    emailConfirmation: false,
    version: 'fake',
    push: false,
  );
  int _keys = 0;

  /// [me]'s default answer; null: the account of [signedInResult].
  MeDto? meResult;

  /// [sessions]' default answer.
  List<SessionInfoDto> sessionsResult = const [];

  /// When set, [sessionsResult] becomes this once a key replacement commits
  /// (the server revokes the tokens).
  List<SessionInfoDto>? sessionsAfterRotate;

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
    final gate = execGate;
    return _async('exec', () async {
      if (gate != null) await gate.future;
      final refusal = refuseCommand?.call(cmd);
      if (refusal != null) throw refusal;
      return execResult;
    });
  }

  /// [hasLocalData]'s answer.
  bool hasLocalDataResult = false;

  @override
  bool hasLocalData() {
    calls.add('hasLocalData');
    return hasLocalDataResult;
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
      throw const VelvetException('not_found', 'no scripted view');
    }
    return v;
  }

  @override
  StarredViewDto starred(String today) {
    calls.add('starred:$today');
    return starredView ??
        StarredViewDto(
          sort: starredSort,
          open: [
            for (final t in starredResult)
              TaskNodeDto(
                task: t,
                subtasks: const [],
                openSubtasks: 0,
                hasSubtasks: false,
              ),
          ],
        );
  }

  /// [search]'s answer for a query, or [searchResult]'s.
  SearchResultDto Function(SearchQueryDto query)? searchAnswer;
  SearchResultDto searchResult = const SearchResultDto(
    groups: [],
    moreInCompleted: false,
    moreInDetails: false,
  );

  /// Every query passed to [search].
  final List<SearchQueryDto> queries = [];

  @override
  SearchResultDto search(SearchQueryDto query, String today) {
    calls.add('search:${query.text}');
    queries.add(query);
    return searchAnswer?.call(query) ?? searchResult;
  }

  List<TagSummaryDto> tagsResult = const [];

  @override
  List<TagSummaryDto> tags() {
    calls.add('tags');
    return tagsResult;
  }

  AgendaViewDto agendaResult = const AgendaViewDto(days: []);

  @override
  AgendaViewDto agenda(String today) {
    calls.add('agenda:$today');
    return agendaResult;
  }

  @override
  TaskItemDto? task(String id) {
    calls.add('task:$id');
    return tasks[id];
  }

  int? nextChangeMs;

  @override
  int? nextChange() => nextChangeMs;

  @override
  ReminderSetDto reminderSet(
    int nowMs,
    int fromMs,
    int toMs,
    int? allDayMinutes,
  ) {
    calls.add('reminders:$fromMs-$toMs');
    reminderArgs.add((from: fromMs, to: toMs, allDayMinutes: allDayMinutes));
    return ReminderSetDto(once: remindersResult, nags: nagsResult);
  }

  @override
  Stream<int> changes() {
    calls.add('changes');
    return _changes.stream;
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
      throw const VelvetException(
        'invalid_input',
        'invalid server URL: must start with http:// or '
            'https://',
      );
    }
    return u;
  }

  /// The names [checkTag] refuses; the core's rules are tested there.
  Set<String> refusedTags = {};

  /// Like the core: trims, and drops a # in front.
  @override
  String checkTag(String name) {
    final t = name.trim().replaceFirst(RegExp('^#+'), '');
    if (refusedTags.contains(t)) {
      throw const VelvetException('invalid_input', "a tag can't be that");
    }
    return t;
  }

  List<String> ownPrioritiesResult = const [];

  @override
  List<String> ownPriorities() => ownPrioritiesResult;

  @override
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline) {
    calls.add('checkRepeat');
    final e = checkRepeatError;
    if (e != null) throw e;
  }

  @override
  Future<ServerInfoDto> accountInfo(String server) => _nextAsync(
    FakeCall('accountInfo', server: server),
    () => serverInfoResult,
  );

  @override
  Future<SignedInDto> signup(
    String server,
    String email,
    String password,
    String deviceName,
    String? invite,
  ) => _nextAsync(
    FakeCall(
      'signup',
      server: server,
      args: {
        'email': email,
        'password': password,
        'deviceName': deviceName,
        'invite': invite,
      },
    ),
    () => signedInResult,
  );

  @override
  Future<SignedInDto> login(
    String server,
    String email,
    String password,
    String deviceName,
  ) => _nextAsync(
    FakeCall(
      'login',
      server: server,
      args: {'email': email, 'password': password, 'deviceName': deviceName},
    ),
    () => signedInResult,
  );

  @override
  Future<SignedInDto> redeem(String server, String grant, String deviceName) =>
      _nextAsync(
        FakeCall(
          'redeem',
          server: server,
          args: {'grant': grant, 'deviceName': deviceName},
        ),
        () => signedInResult,
      );

  @override
  Future<void> logout(String server, String token) => _nextAsync(
    FakeCall('logout', server: server, args: {'token': token}),
    () {},
  );

  @override
  Future<void> pushRegister(
    String server,
    String token,
    String endpoint,
    String p256dh,
    String auth,
  ) => _nextAsync(
    FakeCall(
      'pushRegister',
      server: server,
      args: {
        'token': token,
        'endpoint': endpoint,
        'p256dh': p256dh,
        'auth': auth,
      },
    ),
    () {},
  );

  @override
  Future<void> pushUnregister(String server, String token) => _nextAsync(
    FakeCall('pushUnregister', server: server, args: {'token': token}),
    () {},
  );

  @override
  Future<MeDto> me(String server, String token) => _nextAsync(
    FakeCall('me', server: server, args: {'token': token}),
    () =>
        meResult ??
        MeDto(
          email: 'fake@example.test',
          emailVerified: true,
          clientId: signedInResult.clientId,
          keyFormat: signedInResult.keyFormat,
        ),
  );

  @override
  Future<List<SessionInfoDto>> sessions(String server, String token) =>
      _nextAsync(
        FakeCall('sessions', server: server, args: {'token': token}),
        () => sessionsResult,
      );

  @override
  Future<void> revokeSession(String server, String token, int id) => _nextAsync(
    FakeCall('revokeSession', server: server, args: {'token': token, 'id': id}),
    () {},
  );

  @override
  Future<NewTokenDto> createToken(
    String server,
    String token,
    String name,
    List<String> scopes,
    TokenExpiryDto expiry,
  ) => _nextAsync(
    FakeCall(
      'createToken',
      server: server,
      args: {'token': token, 'name': name, 'scopes': scopes, 'expiry': expiry},
    ),
    () => const NewTokenDto(token: 'fake-agent-token', id: 1),
  );

  @override
  Future<void> changePassword(
    String server,
    String token,
    String current,
    String next,
    List<int> revoke,
  ) => _nextAsync(
    FakeCall(
      'changePassword',
      server: server,
      args: {
        'token': token,
        'current': current,
        'next': next,
        'revoke': revoke,
      },
    ),
    () {},
  );

  @override
  Future<void> checkPassword(String server, String token, String password) =>
      _nextAsync(
        FakeCall(
          'checkPassword',
          server: server,
          args: {'token': token, 'password': password},
        ),
        () {},
      );

  @override
  Future<void> verifyResend(String server, String token) => _nextAsync(
    FakeCall('verifyResend', server: server, args: {'token': token}),
    () {},
  );

  @override
  Future<void> resetRequest(String server, String email) => _nextAsync(
    FakeCall('resetRequest', server: server, args: {'email': email}),
    () {},
  );

  @override
  Future<GrantDto> pair(String server, String token) => _nextAsync(
    FakeCall('pair', server: server, args: {'token': token}),
    () => const GrantDto(grant: 'fake-grant', expiresMs: 0),
  );

  @override
  Future<void> rotateAbort(String server, String token, String password) =>
      _nextAsync(
        FakeCall(
          'rotateAbort',
          server: server,
          args: {'token': token, 'password': password},
        ),
        () {},
      );

  @override
  Future<CommittedDto> rotateCommit(
    String server,
    String token,
    String password,
    PendingKeyDto pending,
  ) => _nextAsync(
    FakeCall(
      'rotateCommit',
      server: server,
      clientId: pending.clientId,
      args: {'token': token, 'password': password, 'pending': pending},
    ),
    () {
      if (sessionsAfterRotate case final after?) sessionsResult = after;
      return const CommittedDto.done(keyFormat: 2);
    },
  );

  @override
  Future<void> deleteAccount(String server, String token, String password) =>
      _nextAsync(
        FakeCall(
          'deleteAccount',
          server: server,
          args: {'token': token, 'password': password},
        ),
        () {},
      );

  /// Default: `fake-key-<n>`, a new one per call.
  @override
  String newKey() =>
      _next(const FakeCall('newKey'), () => 'fake-key-${++_keys}');

  /// Default: `words of <raw>`.
  @override
  String keyWords(String raw) =>
      _next(FakeCall('keyWords', args: {'raw': raw}), () => 'words of $raw');

  /// Default: the trimmed text is the raw key.
  @override
  ParsedKeyDto parseKey(String text) => _next(
    FakeCall('parseKey', args: {'text': text}),
    () => ParsedKeyDto(key: text.trim()),
  );

  /// Default: refused, as the core refuses a text that isn't a code.
  @override
  PairCodeDto parsePairCode(String text) => _next(
    FakeCall('parsePairCode', args: {'text': text}),
    () => throw const VelvetException(
      'invalid_input',
      'invalid pairing code: expected a velvettasks:// link',
    ),
  );

  @override
  String pairLink(String server, String grant, String key) => _next(
    FakeCall('pairLink', server: server, args: {'grant': grant, 'key': key}),
    () => 'velvettasks://pair?server=$server&grant=$grant&key=$key',
  );

  /// Default: the core's shape, the token in the url's path.
  @override
  TaskwarriorSettingsDto taskwarriorSettings(
    String server,
    String token,
    String clientId,
    String key,
  ) => _next(
    FakeCall(
      'taskwarriorSettings',
      server: server,
      clientId: clientId,
      args: {'token': token, 'key': key},
    ),
    () => TaskwarriorSettingsDto(
      serverUrl: '$server/s/$token/',
      clientId: clientId,
      encryptionSecret: key,
    ),
  );

  /// Default: strong (4), no warning.
  @override
  StrengthDto strength(String password, List<String> inputs) => _next(
    FakeCall('strength', args: {'password': password, 'inputs': inputs}),
    () => const StrengthDto(score: 4, suggestions: []),
  );

  @override
  Future<ServerProbeDto> probeSession(SessionConfigDto cfg) =>
      _nextAsync(_cfgCall('probeSession', cfg), () => ServerProbeDto.hasData);

  @override
  Future<KeyFoundDto> checkSessionKey(SessionConfigDto cfg) =>
      _nextAsync(_cfgCall('checkSessionKey', cfg), () => KeyFoundDto.unlocks);

  @override
  Future<SyncResultDto> syncSession(SessionConfigDto cfg) =>
      _nextAsync(_cfgCall('syncSession', cfg), () async {
        await gate?.future;
        return syncResult;
      });

  @override
  Future<JoinCheckDto> checkJoinSession(
    SessionConfigDto cfg,
    String? lastClientId,
  ) => _nextAsync(
    _cfgCall('checkJoinSession', cfg, {'lastClientId': lastClientId}),
    () =>
        joinCheckResult ??
        const JoinCheckDto(
          ask: false,
          sameAccount: false,
          remoteTasks: 0,
          localTasks: 0,
        ),
  );

  @override
  Future<SyncResultDto> joinSession(
    SessionConfigDto cfg,
    String? lastClientId,
    JoinModeDto? mode,
  ) => _nextAsync(
    _cfgCall('joinSession', cfg, {'lastClientId': lastClientId, 'mode': mode}),
    () async {
      await gate?.future;
      return syncResult;
    },
  );

  /// The accounts this device had before.
  Set<String> known = {};

  @override
  Future<String> putBack(
    SessionConfigDto cfg,
    String password,
    String current,
  ) => _nextAsync(_cfgCall('putBack', cfg), () => 'put-back');

  @override
  Future<bool> knowsAccount(String clientId, String? lastClientId) async =>
      known.contains(clientId);

  @override
  Future<RejoinDto> rejoin(SessionConfigDto cfg) => _nextAsync(
    _cfgCall('rejoin', cfg),
    () => const RejoinDto(changed: false, applied: 0, leftOut: 0),
  );

  @override
  Future<SyncResultDto> uploadSession(SessionConfigDto cfg) =>
      _nextAsync(_cfgCall('uploadSession', cfg), () async {
        await gate?.future;
        return syncResult;
      });

  /// Default: a new client id and key, from the config's client id.
  @override
  Future<PendingKeyDto> rotatePrepare(SessionConfigDto cfg, String password) =>
      _nextAsync(
        _cfgCall('rotatePrepare', cfg, {'password': password}),
        () => PendingKeyDto(
          clientId: 'rotated-${cfg.clientId}',
          oldClientId: cfg.clientId,
          key: 'fake-key-${++_keys}',
        ),
      );

  @override
  Future<void> clear() => _nextAsync(const FakeCall('clear'), () {});

  @override
  Future<String?> checkMovedSession(SessionConfigDto cfg) =>
      _nextAsync(_cfgCall('checkMovedSession', cfg), () => null);
}
