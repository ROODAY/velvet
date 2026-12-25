import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api/account.dart' as account;
import '../rust/api/engine.dart' as rust;
import '../rust/api/keys.dart' as keys;
import '../rust/api/policy.dart' as policy;
import '../rust/api/types.dart';
import '../rust/frb_generated.dart';

/// An error from the Rust core. Match on [kind] (and [code]), never on
/// [message].
class VelvetException implements Exception {
  final String kind;
  final String message;

  /// Tells refusals apart: the server's code on an `account` error
  /// (`wrong_password`, `account_disabled`, `http_404`, ...), or
  /// `other_tasks`, `no_tasks` or `choose_join` for the core's rejoin and
  /// join refusals.
  final String? code;

  const VelvetException(this.kind, this.message, {this.code});

  /// The [VelvetException] of a bridge error.
  factory VelvetException.fromBridge(BridgeError e) =>
      VelvetException(e.kind, e.message, code: e.code);

  @override
  String toString() => 'VelvetException($kind): $message';
}

/// The engine as the UI sees it. It computes nothing itself: every view model
/// comes from the Rust core.
abstract class EngineApi {
  Future<void> open(String dir, String tz);
  Future<void> setTz(String tz);
  Future<CommandOutputDto> exec(CommandDto cmd);
  List<ListSummaryDto> lists(String today);
  ListViewDto listView(ListKeyDto key, String today);
  StarredViewDto starred(String today);

  /// The tasks matching [query], grouped by list. Blank text finds nothing,
  /// unless the query has priorities or tags.
  SearchResultDto search(SearchQueryDto query, String today);

  /// Every tag on an open or completed task, in alphabetical order.
  List<TagSummaryDto> tags();

  /// The priorities of the user's own (any but High, Medium and Low) on open
  /// and completed tasks, in alphabetical order.
  List<String> ownPriorities();

  /// Every open task with a date or a deadline, grouped by day.
  AgendaViewDto agenda(String today);
  TaskItemDto? task(String id);

  /// When the views next change within the day (epoch ms): a task's time
  /// passes, or a waiting one shows. Null when nothing is left.
  int? nextChange();

  /// What to arm at [nowMs]: the tasks that keep reminding, and the single
  /// reminders from [fromMs] to [toMs] that those do not stand for.
  ReminderSetDto reminderSet(
    int nowMs,
    int fromMs,
    int toMs,
    int? allDayMinutes,
  );

  /// A broadcast stream of engine revisions, one per change.
  Stream<int> changes();

  /// The server an unfinished [uploadSession] is for, or null. The core
  /// keeps it: while set, syncs and joins to it retry the upload, and to any
  /// other server fail with `upload_pending` (except a keep-remote join).
  Future<String?> pendingUpload();

  /// Whether this device holds a live task or list.
  bool hasLocalData();

  /// The canonical form of a server URL. Throws [VelvetException]
  /// (`invalid_input`) with the reason.
  String normalizeServer(String url);

  /// Asks the core whether saving [rule] on a task with [when] and [deadline]
  /// would be accepted. Throws [VelvetException] with the core's message if not.
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline);

  /// Checks the name of a new tag, and returns the name to store (without a `#`
  /// in front). Throws [VelvetException] (`invalid_input`) with the reason.
  String checkTag(String name);

  // ---- accounts (each takes the server; the account routes a token) ----

  /// The server's `GET info`.
  Future<ServerInfoDto> accountInfo(String server);
  Future<SignedInDto> signup(
    String server,
    String email,
    String password,
    String deviceName,
    String? invite,
  );
  Future<SignedInDto> login(
    String server,
    String email,
    String password,
    String deviceName,
  );

  /// A session from a pairing code's grant.
  Future<SignedInDto> redeem(String server, String grant, String deviceName);

  /// Revokes the session [token].
  Future<void> logout(String server, String token);

  /// Registers this session for UnifiedPush at [endpoint]; [p256dh] and
  /// [auth] are the subscription keys, base64url without padding.
  Future<void> pushRegister(
    String server,
    String token,
    String endpoint,
    String p256dh,
    String auth,
  );

  /// Removes this session's push registration.
  Future<void> pushUnregister(String server, String token);
  Future<MeDto> me(String server, String token);
  Future<List<SessionInfoDto>> sessions(String server, String token);
  Future<void> revokeSession(String server, String token, int id);

  /// A new agent token with [scopes], shown once.
  Future<NewTokenDto> createToken(
    String server,
    String token,
    String name,
    List<String> scopes,
    TokenExpiryDto expiry,
  );

  /// Changes the password and signs out the sessions in [revoke].
  Future<void> changePassword(
    String server,
    String token,
    String current,
    String next,
    List<int> revoke,
  );

  /// Throws `account` with the code `wrong_password` for a wrong password.
  Future<void> checkPassword(String server, String token, String password);

  Future<void> verifyResend(String server, String token);
  Future<void> resetRequest(String server, String email);

  /// A single-use pairing grant for setting up another device.
  Future<GrantDto> pair(String server, String token);

  /// Drops a pending key rotation.
  Future<void> rotateAbort(String server, String token, String password);

  /// Commits the rotation [pending] (from [rotatePrepare]).
  Future<CommittedDto> rotateCommit(
    String server,
    String token,
    String password,
    PendingKeyDto pending,
  );
  Future<void> deleteAccount(String server, String token, String password);

  /// A new encryption key: the 43-character raw form.
  String newKey();

  /// The 24 words of the raw key [raw].
  String keyWords(String raw);

  /// A key typed or pasted (24 words or raw), as its raw form.
  ParsedKeyDto parseKey(String text);

  /// A `velvettasks://pair` code.
  PairCodeDto parsePairCode(String text);

  /// A `velvettasks://pair` code for [grant] and the raw key [key].
  String pairLink(String server, String grant, String key);

  /// Taskwarrior's three sync settings for the agent token [token], the
  /// account's [clientId] and the raw key [key]. Holds the token and the key:
  /// never log them.
  TaskwarriorSettingsDto taskwarriorSettings(
    String server,
    String token,
    String clientId,
    String key,
  );

  /// How guessable [password] is; [inputs] are words it shouldn't lean on.
  StrengthDto strength(String password, List<String> inputs);

  /// What the server holds for the session's account, through the session.
  Future<ServerProbeDto> probeSession(SessionConfigDto cfg);

  /// Whether [cfg]'s key opens the account's data; throws `wrong_key`.
  Future<KeyFoundDto> checkSessionKey(SessionConfigDto cfg);

  // ---- session sync (the engine) ----

  Future<SyncResultDto> syncSession(SessionConfigDto cfg);
  Future<JoinCheckDto> checkJoinSession(
    SessionConfigDto cfg,
    String? lastClientId,
  );

  /// This device had the account under [clientId], now or before its key was
  /// replaced. [lastClientId]: of the account it last synced with.
  Future<bool> knowsAccount(String clientId, String? lastClientId);

  /// The server was restored to before this device's key ([cfg]: its client id
  /// from then, and this device's key): puts the account back under that key.
  /// Returns its new client id. [current]: the client id this device had.
  Future<String> putBack(SessionConfigDto cfg, String password, String current);

  /// [mode] also takes [JoinModeDto.rejoin].
  Future<SyncResultDto> joinSession(
    SessionConfigDto cfg,
    String? lastClientId,
    JoinModeDto? mode,
  );

  /// Combines this device with the account's new history.
  Future<RejoinDto> rejoin(SessionConfigDto cfg);
  Future<SyncResultDto> uploadSession(SessionConfigDto cfg);

  /// Starts a key rotation and uploads the tasks under a new key. Keep the
  /// pending key until [rotateCommit] says what happened.
  Future<PendingKeyDto> rotatePrepare(SessionConfigDto cfg, String password);

  /// Empties this device's storage (unsynced changes included).
  Future<void> clear();

  /// The server's new address when the session's server says it moved to a
  /// server that has the account's data, else null.
  Future<String?> checkMovedSession(SessionConfigDto cfg);
}

Future<void>? _rustInit;

// A load that failed after the bridge took its state (a failing Rust
// initialiser) leaves it initialised: a second `RustLib.init` would throw
// "twice", so the retry accepts that state.
//
// On iOS the static library is linked into the rust_builder pod's framework,
// which is named after the pod (rust_lib_velvet), not after the crate
// (velvet_mobile) that the bridge's default loader looks for.
Future<void> _loadRust(ExternalLibrary? l) => RustLib.instance.initialized
    ? Future<void>.value()
    : RustLib.init(
        externalLibrary:
            l ??
            (Platform.isIOS
                ? ExternalLibrary.open(
                    'rust_lib_velvet.framework/rust_lib_velvet',
                  )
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

/// Runs [f], turning a [BridgeError] into a [VelvetException].
T _guard<T>(T Function() f) {
  try {
    return f();
  } on BridgeError catch (e) {
    throw VelvetException.fromBridge(e);
  }
}

Future<T> _guardAsync<T>(Future<T> Function() f) async {
  try {
    return await f();
  } on BridgeError catch (e) {
    throw VelvetException.fromBridge(e);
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
  bool hasLocalData() => _guard(rust.hasLocalData);

  @override
  List<ListSummaryDto> lists(String today) =>
      _guard(() => rust.lists(today: today));

  @override
  ListViewDto listView(ListKeyDto key, String today) =>
      _guard(() => rust.listView(key: key, today: today));

  @override
  StarredViewDto starred(String today) =>
      _guard(() => rust.starred(today: today));

  @override
  SearchResultDto search(SearchQueryDto query, String today) =>
      _guard(() => rust.search(query: query, today: today));

  @override
  List<TagSummaryDto> tags() => _guard(() => rust.tags());

  @override
  List<String> ownPriorities() => _guard(() => rust.ownPriorities());

  @override
  AgendaViewDto agenda(String today) => _guard(() => rust.agenda(today: today));

  @override
  TaskItemDto? task(String id) => _guard(() => rust.task(id: id));

  @override
  int? nextChange() => _guard(() => rust.nextChange());

  @override
  ReminderSetDto reminderSet(
    int nowMs,
    int fromMs,
    int toMs,
    int? allDayMinutes,
  ) => _guard(
    () => rust.reminderSet(
      nowMs: nowMs,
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
          e is BridgeError ? VelvetException.fromBridge(e) : e,
          st,
        );
      },
      onDone: () => _source = null,
    );
    return controller.stream;
  }

  @override
  Future<String?> pendingUpload() => _guardAsync(rust.pendingUpload);

  @override
  String normalizeServer(String url) =>
      _guard(() => keys.normalizeServer(url: url));

  @override
  void checkRepeat(RepeatRuleDto rule, WhenDto? when, String? deadline) =>
      _guard(
        () => policy.checkRepeat(rule: rule, when: when, deadline: deadline),
      );

  @override
  String checkTag(String name) => _guard(() => policy.checkTag(name: name));

  @override
  Future<ServerInfoDto> accountInfo(String server) =>
      _guardAsync(() => account.accountInfo(server: server));

  @override
  Future<SignedInDto> signup(
    String server,
    String email,
    String password,
    String deviceName,
    String? invite,
  ) => _guardAsync(
    () => account.signup(
      server: server,
      email: email,
      password: password,
      deviceName: deviceName,
      invite: invite,
    ),
  );

  @override
  Future<SignedInDto> login(
    String server,
    String email,
    String password,
    String deviceName,
  ) => _guardAsync(
    () => account.login(
      server: server,
      email: email,
      password: password,
      deviceName: deviceName,
    ),
  );

  @override
  Future<SignedInDto> redeem(String server, String grant, String deviceName) =>
      _guardAsync(
        () => account.redeem(
          server: server,
          grant: grant,
          deviceName: deviceName,
        ),
      );

  @override
  Future<void> logout(String server, String token) =>
      _guardAsync(() => account.logout(server: server, token: token));

  @override
  Future<void> pushRegister(
    String server,
    String token,
    String endpoint,
    String p256dh,
    String auth,
  ) => _guardAsync(
    () => account.pushRegister(
      server: server,
      token: token,
      endpoint: endpoint,
      p256Dh: p256dh,
      auth: auth,
    ),
  );

  @override
  Future<void> pushUnregister(String server, String token) =>
      _guardAsync(() => account.pushUnregister(server: server, token: token));

  @override
  Future<MeDto> me(String server, String token) =>
      _guardAsync(() => account.me(server: server, token: token));

  @override
  Future<List<SessionInfoDto>> sessions(String server, String token) =>
      _guardAsync(() => account.sessions(server: server, token: token));

  @override
  Future<void> revokeSession(String server, String token, int id) =>
      _guardAsync(
        () => account.revokeSession(server: server, token: token, id: id),
      );

  @override
  Future<NewTokenDto> createToken(
    String server,
    String token,
    String name,
    List<String> scopes,
    TokenExpiryDto expiry,
  ) => _guardAsync(
    () => account.createToken(
      server: server,
      token: token,
      name: name,
      scopes: scopes,
      expiry: expiry,
    ),
  );

  @override
  Future<void> changePassword(
    String server,
    String token,
    String current,
    String next,
    List<int> revoke,
  ) => _guardAsync(
    () => account.changePassword(
      server: server,
      token: token,
      current: current,
      new_: next,
      revoke: Int64List.fromList(revoke),
    ),
  );

  @override
  Future<void> checkPassword(String server, String token, String password) =>
      _guardAsync(
        () => account.checkPassword(
          server: server,
          token: token,
          password: password,
        ),
      );

  @override
  Future<void> verifyResend(String server, String token) =>
      _guardAsync(() => account.verifyResend(server: server, token: token));

  @override
  Future<void> resetRequest(String server, String email) =>
      _guardAsync(() => account.resetRequest(server: server, email: email));

  @override
  Future<GrantDto> pair(String server, String token) =>
      _guardAsync(() => account.pair(server: server, token: token));

  @override
  Future<void> rotateAbort(String server, String token, String password) =>
      _guardAsync(
        () => account.rotateAbort(
          server: server,
          token: token,
          password: password,
        ),
      );

  @override
  Future<CommittedDto> rotateCommit(
    String server,
    String token,
    String password,
    PendingKeyDto pending,
  ) => _guardAsync(
    () => account.rotateCommit(
      server: server,
      token: token,
      password: password,
      pending: pending,
    ),
  );

  @override
  Future<void> deleteAccount(String server, String token, String password) =>
      _guardAsync(
        () => account.deleteAccount(
          server: server,
          token: token,
          password: password,
        ),
      );

  @override
  String newKey() => _guard(account.newKey);

  @override
  String keyWords(String raw) => _guard(() => account.keyWords(raw: raw));

  @override
  ParsedKeyDto parseKey(String text) =>
      _guard(() => account.parseKey(text: text));

  @override
  PairCodeDto parsePairCode(String text) =>
      _guard(() => account.parsePairCode(text: text));

  @override
  String pairLink(String server, String grant, String key) =>
      _guard(() => account.pairLink(server: server, grant: grant, key: key));

  @override
  TaskwarriorSettingsDto taskwarriorSettings(
    String server,
    String token,
    String clientId,
    String key,
  ) => _guard(
    () => account.taskwarriorSettings(
      server: server,
      token: token,
      clientId: clientId,
      key: key,
    ),
  );

  @override
  StrengthDto strength(String password, List<String> inputs) =>
      _guard(() => account.strength(password: password, inputs: inputs));

  @override
  Future<ServerProbeDto> probeSession(SessionConfigDto cfg) =>
      _guardAsync(() => account.probeSession(cfg: cfg));

  @override
  Future<KeyFoundDto> checkSessionKey(SessionConfigDto cfg) =>
      _guardAsync(() => account.checkSessionKey(cfg: cfg));

  @override
  Future<SyncResultDto> syncSession(SessionConfigDto cfg) =>
      _guardAsync(() => rust.syncSession(cfg: cfg));

  @override
  Future<JoinCheckDto> checkJoinSession(
    SessionConfigDto cfg,
    String? lastClientId,
  ) => _guardAsync(
    () => rust.checkJoinSession(cfg: cfg, lastClientId: lastClientId),
  );

  @override
  Future<SyncResultDto> joinSession(
    SessionConfigDto cfg,
    String? lastClientId,
    JoinModeDto? mode,
  ) => _guardAsync(
    () => rust.joinSession(cfg: cfg, lastClientId: lastClientId, mode: mode),
  );

  @override
  Future<RejoinDto> rejoin(SessionConfigDto cfg) =>
      _guardAsync(() => rust.rejoin(cfg: cfg));

  @override
  Future<String> putBack(
    SessionConfigDto cfg,
    String password,
    String current,
  ) => _guardAsync(
    () => rust.putBack(cfg: cfg, password: password, current: current),
  );

  @override
  Future<bool> knowsAccount(String clientId, String? lastClientId) =>
      _guardAsync(
        () => rust.knowsAccount(clientId: clientId, lastClientId: lastClientId),
      );

  @override
  Future<SyncResultDto> uploadSession(SessionConfigDto cfg) =>
      _guardAsync(() => rust.uploadSession(cfg: cfg));

  @override
  Future<PendingKeyDto> rotatePrepare(SessionConfigDto cfg, String password) =>
      _guardAsync(() => rust.rotatePrepare(cfg: cfg, password: password));

  @override
  Future<void> clear() => _guardAsync(rust.clear);

  @override
  Future<String?> checkMovedSession(SessionConfigDto cfg) =>
      _guardAsync(() => keys.checkMovedSession(cfg: cfg));
}
