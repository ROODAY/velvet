// The account operations: the port of the web worker's account ops in
// `apps/web/src/engine/core.ts` (its `handle` cases from signOut to
// deleteAccount, `rotateKey`, `adopt`, `joined` and `withSession`). Every op
// that changes this device's sync runs inside `SyncController.holdForJoin`
// (the web's `exclusive`), one at a time, and asks for a sync when it ends.
//
// Android differences: the web's sync-state events are the controller's own
// attempt here (no status setter): an op that changes the sync asks for a
// sync, whose attempt reads the new status (signed out, local,
// rotationUnfinished). The setup code's countdown starts at [Clock.now] when
// the code arrives (as the web's 10 minutes from receipt).

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../push/push_service.dart';
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/secret_store.dart';
import '../state/settings.dart';
import '../state/sync_controller.dart';
import 'session_sync.dart';
import 'session_sync.dart' as session_sync show chooseLocalOnly;
import 'signin.dart';

/// The name of the token Set up Taskwarrior makes (velvet-core's
/// `taskwarrior::TOKEN_NAME`, which the CLI and the web use too).
const taskwarriorTokenName = 'Taskwarrior';

/// A session list holds a Taskwarrior token.
bool hasTaskwarrior(Iterable<SessionInfoDto> sessions) =>
    sessions.any((s) => s.kind == 'token' && s.name == taskwarriorTokenName);

/// The words of a `signed_out` refusal (also the sync status's).
const signedOutText = 'Signed out. Sign in again to keep syncing.';

/// The words of an op refused because another one is changing the sync.
const busyText =
    "Something else is changing this device's sync. Try again in a moment.";

/// The words when this device's key isn't the account's: another device
/// replaced it, or put back an older one after a restored server.
const replacedElsewhereText =
    'This account now uses a different encryption key. A signed-in device '
    'shows it.';

/// The device's account, without a secret (the web's `AccountState`).
@immutable
class AccountState {
  final String server;
  final String email;
  final String clientId;

  /// 1 or 2.
  final int keyFormat;

  /// A session is stored.
  final bool signedIn;

  /// This device has synced with the account (`lastClientId` is set).
  final bool syncedBefore;

  /// This device holds an unfinished key replacement's key: removing the
  /// data loses it.
  final bool pendingKey;

  const AccountState({
    required this.server,
    required this.email,
    required this.clientId,
    required this.keyFormat,
    required this.signedIn,
    required this.syncedBefore,
    required this.pendingKey,
  });

  @override
  bool operator ==(Object other) =>
      other is AccountState &&
      other.server == server &&
      other.email == email &&
      other.clientId == clientId &&
      other.keyFormat == keyFormat &&
      other.signedIn == signedIn &&
      other.syncedBefore == syncedBefore &&
      other.pendingKey == pendingKey;

  @override
  int get hashCode => Object.hash(
    server,
    email,
    clientId,
    keyFormat,
    signedIn,
    syncedBefore,
    pendingKey,
  );

  @override
  String toString() =>
      'AccountState($clientId, format $keyFormat, signedIn: $signedIn)';
}

/// A new agent token, with what an agent needs besides the key (as
/// `velvet token create` prints). Holds a secret: shown once, never logged.
@immutable
class CreatedToken {
  final String token;
  final int id;
  final String server;
  final String clientId;
  final int keyFormat;

  const CreatedToken({
    required this.token,
    required this.id,
    required this.server,
    required this.clientId,
    required this.keyFormat,
  });

  @override
  String toString() => 'CreatedToken($id, <redacted>)';
}

/// A setup code for another device and when it arrived (it lasts 10
/// minutes from then). Holds the key: never log it.
@immutable
class PairCodeResult {
  final String code;
  final DateTime receivedAt;

  const PairCodeResult({required this.code, required this.receivedAt});

  @override
  String toString() => 'PairCodeResult(<redacted>, $receivedAt)';
}

/// The account's key: its 24 [words] and its [raw] form. Never log it.
@immutable
class ShownKey {
  final String words;
  final String raw;

  const ShownKey({required this.words, required this.raw});

  @override
  String toString() => 'ShownKey(<redacted>)';
}

/// How [AccountService.rotateKey] ended.
@immutable
sealed class RotateOutcome {
  const RotateOutcome();
}

/// The key was replaced: this device uses the new one, its 24 [words].
/// [replayed]: what the rejoin did with this device's changes. [earlier]: an earlier
/// replacement from this device had gone through, so no new one started and
/// this is its key.
final class RotateDone extends RotateOutcome {
  final String words;
  final Replayed replayed;
  final bool earlier;

  const RotateDone({
    required this.words,
    required this.replayed,
    this.earlier = false,
  });

  @override
  String toString() => 'RotateDone(<redacted>, replayed: $replayed)';
}

/// The commit's outcome is unknown: the pending key stays, and the sync
/// reads `rotationUnfinished` until it settles.
final class RotateUnknown extends RotateOutcome {
  const RotateUnknown();

  @override
  bool operator ==(Object other) => other is RotateUnknown;

  @override
  int get hashCode => (RotateUnknown).hashCode;

  @override
  String toString() => 'RotateUnknown()';
}

/// The account operations for the settings, the sign-in screens and the
/// e2e rig. Every error is a [VelvetException] with the core's kind (and
/// code), or the error as the core or the stores threw it; a [StateError]
/// from [chooseLocalOnly].
class AccountService {
  final EngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final SyncController sync;

  /// The app's sign-in: a sign-out cancels the one in progress.
  final SignIn signIn;
  final Clock clock;

  /// Instant sync, turned off when the device leaves its account.
  final PushService? push;

  AccountService({
    required this.engine,
    required this.settings,
    required this.secrets,
    required this.sync,
    required this.signIn,
    this.clock = const Clock(),
    this.push,
  }) {
    // A session the server revoked is deleted by whichever sync found out; the
    // push registration goes with it (the server already forgot it).
    if (push != null) sync.addListener(_signedOutCheck);
  }

  void _signedOutCheck() {
    final push = this.push;
    if (push == null || sync.status != SyncStatus.signedOut) return;
    // Right after a sign-in the status reads signed out until its sync runs.
    if (push.state == InstantSyncState.hidden || _busy) return;
    unawaited(() async {
      try {
        if (await secrets.session.read() != null) return;
        await push.disable(unregisterServer: false);
      } on Object catch (e) {
        debugPrint('account: push cleanup failed: ${_kindOf(e)}');
      }
    }());
  }

  bool _busy = false;

  /// Runs [f] with no sync starting (one in flight finishes first), one op
  /// at a time: a second one meanwhile throws `busy`. A sync is asked for
  /// inside the hold, so it runs once, as the hold ends: always, or with
  /// [syncIf] only when [f] succeeded and [syncIf] says so for its result.
  Future<T> _held<T>(
    Future<T> Function() f, {
    bool Function(T out)? syncIf,
  }) async {
    if (_busy) {
      throw const VelvetException('invalid_input', busyText, code: 'busy');
    }
    _busy = true;
    late T out;
    try {
      await sync.holdForJoin(() async {
        var ask = syncIf == null;
        try {
          out = await f();
          ask = syncIf?.call(out) ?? true;
        } finally {
          if (ask) unawaited(sync.syncNow(reason: 'account'));
        }
      });
    } finally {
      _busy = false;
    }
    return out;
  }

  static bool _never(Object? _) => false;

  /// This device's session, or the signed-out error.
  Future<SignedSession> _signed() async {
    final x = await signedSession(settings, secrets);
    if (x == null) throw const VelvetException('signed_out', signedOutText);
    return x;
  }

  /// Runs an account request with this device's session; a `signed_out`
  /// answer deletes the session (only the one that failed: a sign-in may
  /// have stored a newer one meanwhile) and asks for a sync, which reads
  /// signed out.
  Future<T> _withSession<T>(Future<T> Function(SignedSession x) f) async {
    final x = await _signed();
    try {
      return await f(x);
    } on VelvetException catch (e) {
      if (e.kind == 'signed_out' && await deleteSessionIf(secrets, x.token)) {
        unawaited(sync.syncNow(reason: 'signed-out'));
      }
      rethrow;
    }
  }

  /// The account, or null when the device has none (or no server).
  Future<AccountState?> account() async {
    final a = settings.account;
    final server = settings.serverUrl;
    if (a == null || server == null) return null;
    final session = await secrets.session.read();
    final pending = await secrets.pendingKey.read();
    return AccountState(
      server: server,
      email: a.email,
      clientId: a.clientId,
      keyFormat: a.keyFormat,
      signedIn: session != null,
      syncedBefore: settings.lastClientId != null,
      pendingKey: pending != null,
    );
  }

  /// The server's `info` (signup policy, email confirmation). Throws
  /// `invalid_input` for an address that isn't one.
  Future<ServerInfoDto> serverInfo(String server) =>
      engine.accountInfo(engine.normalizeServer(server));

  /// Runs a [SignIn] step ([f]) with the sync held. A sign-in that ends
  /// stored ([DoneStep], [UnconfirmedStep]) is synced next.
  Future<SignInStep> signInOp(Future<SignInStep> Function() f) async {
    final step = await _held(
      f,
      syncIf: (step) => step is DoneStep || step is UnconfirmedStep,
    );
    if (step is DoneStep) {
      unawaited(
        push?.start().catchError((Object e) {
          debugPrint('account: push start failed: ${_kindOf(e)}');
        }),
      );
    }
    return step;
  }

  /// Signs this device out: the session is revoked (best effort) and
  /// deleted; the key and the tasks stay. With [removeData], the tasks, every
  /// secret and the account's preferences go too: the app shows Welcome.
  Future<void> signOut({required bool removeData}) => _held(() async {
    await signIn.cancel();
    // While the session still exists, so the server's registration goes too.
    await push?.disable(unregisterServer: true);
    final server = settings.serverUrl;
    final token = await secrets.session.read();
    if (server != null && token != null) {
      try {
        await engine.logout(server, token);
      } on Object catch (e) {
        // The session goes from this device whatever the server says.
        debugPrint("account: couldn't revoke the session: ${_kindOf(e)}");
      }
    }
    await secrets.session.delete();
    if (removeData) {
      await engine.clear();
      await secrets.clearAll();
      settings.account = null;
      settings.serverUrl = null;
      settings.lastClientId = null;
      settings.lastUid = null;
      settings.lastEmail = null;
      settings.lastMoveCheck = null;
      settings.movedNotice = null;
      // They can name a list.
      settings.startList = null;
      settings.lastList = null;
      settings.addDraft = null;
      settings.mode = DeviceMode.welcome;
    }
  });

  Future<MeDto> me() => _withSession((x) => engine.me(x.server, x.token));

  Future<List<SessionInfoDto>> sessions() =>
      _withSession((x) => engine.sessions(x.server, x.token));

  Future<void> revokeSession(int id) =>
      _withSession((x) => engine.revokeSession(x.server, x.token, id));

  /// A new agent token, shown once.
  Future<CreatedToken> createToken(
    String name,
    List<String> scopes,
    TokenExpiryDto expiry,
  ) => _withSession((x) async {
    final t = await engine.createToken(x.server, x.token, name, scopes, expiry);
    return CreatedToken(
      token: t.token,
      id: t.id.toInt(),
      server: x.server,
      clientId: x.account.clientId,
      keyFormat: x.account.keyFormat,
    );
  });

  /// Changes the password and signs out the sessions in [revoke].
  Future<void> changePassword(String current, String next, List<int> revoke) =>
      _withSession(
        (x) => engine.changePassword(x.server, x.token, current, next, revoke),
      );

  Future<void> verifyResend() =>
      _withSession((x) => engine.verifyResend(x.server, x.token));

  /// "Forgot password?": the server emails a reset link (it opens the web
  /// app).
  Future<void> resetRequest(String server, String email) =>
      engine.resetRequest(engine.normalizeServer(server), email);

  /// A setup code for another device. Held: a key replacement can't hand out
  /// the key it is replacing.
  Future<PairCodeResult> pairCode() => _held(
    () => _withSession((x) async {
      final g = await engine.pair(x.server, x.token);
      return PairCodeResult(
        code: engine.pairLink(x.server, g.grant, x.key),
        receivedAt: clock.now(),
      );
    }),
    syncIf: _never,
  );

  /// The account's key, after the password is checked. Held: a key
  /// replacement can't hand out the key it is replacing.
  Future<ShownKey> showKey(String password) => _held(
    () => _withSession((x) async {
      await engine.checkPassword(x.server, x.token, password);
      return ShownKey(words: engine.keyWords(x.key), raw: x.key);
    }),
    syncIf: _never,
  );

  /// After the password, creates a token named Taskwarrior (sync only, no
  /// expiry) and returns Taskwarrior's settings for it (the key among them)
  /// and the token's id. Held, as [showKey]: a key replacement can't hand out
  /// the key it is replacing.
  Future<({TaskwarriorSettingsDto settings, int tokenId})> setUpTaskwarrior(
    String password,
  ) => _held(
    () => _withSession((x) async {
      await engine.checkPassword(x.server, x.token, password);
      final t = await engine.createToken(
        x.server,
        x.token,
        taskwarriorTokenName,
        const [],
        const TokenExpiryDto.never(),
      );
      final settings = engine.taskwarriorSettings(
        x.server,
        t.token,
        x.account.clientId,
        x.key,
      );
      return (settings: settings, tokenId: t.id.toInt());
    }),
    syncIf: _never,
  );

  /// The new key, after a commit (or a pending key's settle) went through:
  /// adopts it and rejoins. A failed rejoin leaves the pending key, so the
  /// sync that follows the op rejoins again; it adds nothing yet.
  Future<Replayed> _adopt(SignedSession x, PendingKeyDto p) async {
    final adopted = await adoptPending(settings, secrets, x, p);
    try {
      final r = await rejoinAdopted(engine, settings, secrets, adopted);
      return (applied: r.applied, leftOut: r.leftOut);
    } on Object catch (e) {
      debugPrint(
        "account: the key was replaced, but this device couldn't switch to "
        'it yet: ${_kindOf(e)}',
      );
      return (applied: 0, leftOut: 0);
    }
  }

  /// Replaces the account's encryption key (the web's `rotateKey`). A
  /// pending key from an earlier replacement is settled first (one still
  /// open is aborted). Throws a dropped commit's error, with the pending key
  /// deleted and the old key still in use.
  Future<RotateOutcome> rotateKey(String password) => _held(
    () => _withSession((x) async {
      await engine.checkPassword(x.server, x.token, password);
      final earlier = await secrets.pendingKey.read();
      if (earlier != null) {
        var now = await engine.me(x.server, x.token);
        var outcome = pendingOutcome(
          earlier.clientId,
          earlier.oldClientId,
          false,
          now.clientId,
        );
        if (outcome == PendingOutcome.keep) {
          await engine.rotateAbort(x.server, x.token, password);
          now = await engine.me(x.server, x.token);
          outcome = pendingOutcome(
            earlier.clientId,
            earlier.oldClientId,
            true,
            now.clientId,
          );
        }
        if (outcome == PendingOutcome.adopt) {
          final replayed = await _adopt(x, earlier);
          return RotateDone(
            words: engine.keyWords(earlier.key),
            replayed: replayed,
            earlier: true,
          );
        }
        await secrets.pendingKey.delete();
      }
      final account = await engine.me(x.server, x.token);
      if (account.clientId != x.account.clientId) {
        throw const VelvetException('invalid_input', replacedElsewhereText);
      }
      final cfg = SessionConfigDto(
        server: x.server,
        token: x.token,
        clientId: x.account.clientId,
        key: x.key,
        keyFormat: 2,
      );
      // Any failure here leaves the old key in use.
      final p = await engine.rotatePrepare(cfg, password);
      try {
        // From before the commit until its outcome is known.
        await secrets.pendingKey.write(p);
      } on Object {
        try {
          await engine.rotateAbort(x.server, x.token, password);
        } on Object {
          // The store's error is the one to report.
        }
        rethrow;
      }
      final commit = await engine.rotateCommit(x.server, x.token, password, p);
      switch (commit) {
        case CommittedDto_Dropped(:final error):
          await secrets.pendingKey.delete();
          throw VelvetException.fromBridge(error);
        case CommittedDto_Unknown():
          // The sync after the op reads rotationUnfinished by itself.
          return const RotateUnknown();
        case CommittedDto_Done():
          final replayed = await _adopt(x, p);
          return RotateDone(words: engine.keyWords(p.key), replayed: replayed);
      }
    }),
  );

  /// Cancels an unfinished key replacement (the server answers 204 when none
  /// is open), then settles this device's pending key: adopted when the
  /// replacement had gone through, else dropped.
  Future<AbortSettled> rotateAbort(String password) => _held(
    () => _withSession((x) async {
      await engine.rotateAbort(x.server, x.token, password);
      return settleAborted(settings, secrets, x, me: engine.me, adopt: _adopt);
    }),
  );

  /// Deletes the account on the server. The device keeps its tasks, local
  /// only, and forgets the account (a pending key of it goes too).
  Future<void> deleteAccount(String password) => _held(
    () => _withSession((x) async {
      await engine.deleteAccount(x.server, x.token, password);
      await forgetAccount(settings, secrets, dropPending: true);
      await push?.disable(unregisterServer: false);
    }),
  );

  /// After an upload or a join the person chose: records the account, and
  /// finishes an adopted key's switch (its pending key is this account's
  /// now), so the next sync doesn't adopt and rejoin it again.
  Future<void> _joined(SignedSession x) async {
    final p = await secrets.pendingKey.read();
    if (p != null && p.clientId == x.account.clientId) {
      await finishAdopted(settings, secrets, x);
    } else {
      settings.lastClientId = x.account.clientId;
    }
  }

  /// The unknown-account recovery: uploads this device's tasks to the
  /// session's server.
  Future<void> uploadSession() => _held(
    () => _withSession((x) async {
      await engine.uploadSession(configOf(x));
      await _joined(x);
    }),
  );

  /// The history-mismatch recovery with [mode]; returns what a
  /// [JoinModeDto.rejoin] did with this device's changes (none for the
  /// others).
  Future<Replayed> resolveSession(JoinModeDto mode) => _held(
    () => _withSession((x) async {
      final cfg = configOf(x);
      final Replayed replayed;
      if (mode == JoinModeDto.rejoin) {
        final r = await engine.rejoin(cfg);
        replayed = (applied: r.applied, leftOut: r.leftOut);
      } else {
        await engine.joinSession(cfg, settings.lastClientId, mode);
        replayed = (applied: 0, leftOut: 0);
      }
      await _joined(x);
      return replayed;
    }),
  );

  /// "Use on this device only" (see `chooseLocalOnly` in session_sync.dart):
  /// a signed-in device is refused with a [StateError].
  Future<void> chooseLocalOnly() => _held(() async {
    await session_sync.chooseLocalOnly(settings, secrets);
    await push?.disable(unregisterServer: false);
  });
}

/// An error's kind or type, for a log line (never its message).
String _kindOf(Object e) => e is VelvetException ? e.kind : '${e.runtimeType}';
