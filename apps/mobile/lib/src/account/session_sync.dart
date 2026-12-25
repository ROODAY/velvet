// One sync attempt through the account's session, shared by the app's
// SyncController and the WorkManager task: the port of the web's
// `apps/web/src/engine/session.ts` (the CLI's `sync`, `sync_error` and
// `rejected_why`), plus the pending-key settle. Unlike the web, Android
// follows a server move itself (the daily check and the check after an
// unreachable sync), so it has no `moved` status.

import 'dart:async';
import 'dart:io';

import '../core/engine.dart';
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/secret_store.dart';
import '../state/settings.dart';
import '../util/host.dart';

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

  /// The session is gone (revoked, expired, or the key replaced elsewhere):
  /// no request is made until a sign-in.
  signedOut,
  emailUnconfirmed,
  rotationInProgress,
  rotationUnfinished,
  disabled,

  /// The data is from a newer Velvet: this one reads it but neither writes
  /// nor syncs until it is updated.
  updateRequired,
}

/// velvet-core's `rotation::pending_outcome`: what becomes of a pending key
/// once the account's client id is known.
enum PendingOutcome { adopt, drop, keep }

/// How this device's pending key settled in an attempt.
enum KeySettled { adopted, dropped }

PendingOutcome pendingOutcome(
  String pending,
  String old,
  bool aborted,
  String? now,
) {
  if (now != null && now == pending) return PendingOutcome.adopt;
  if (now != null && (aborted || now != old)) return PendingOutcome.drop;
  return PendingOutcome.keep;
}

/// A signed-in device's session: everything a session request needs. Holds
/// secrets: never log or print it.
class SignedSession {
  final String server;
  final String token;
  final AccountRecord account;
  final String key;

  const SignedSession({
    required this.server,
    required this.token,
    required this.account,
    required this.key,
  });

  SignedSession copyWith({
    String? server,
    AccountRecord? account,
    String? key,
  }) => SignedSession(
    server: server ?? this.server,
    token: token,
    account: account ?? this.account,
    key: key ?? this.key,
  );

  @override
  String toString() => 'SignedSession(${account.clientId})';
}

/// The core's session config.
SessionConfigDto configOf(SignedSession x) => SessionConfigDto(
  server: x.server,
  token: x.token,
  clientId: x.account.clientId,
  key: x.key,
  keyFormat: x.account.keyFormat,
);

/// The stored session, or null when the device has no account, no server,
/// no session or no key. Reads the secrets fresh.
Future<SignedSession?> signedSession(AppSettings s, SecretStore secrets) async {
  final account = s.account;
  final server = s.serverUrl;
  if (account == null || server == null) return null;
  final token = await secrets.session.read();
  if (token == null) return null;
  final key = await secrets.encryptionKey.read();
  if (key == null) return null;
  return SignedSession(
    server: server,
    token: token,
    account: account,
    key: key,
  );
}

/// Whether [token] is still the stored session. An attempt runs on the
/// session it read at its start; a sign-out and sign-in meanwhile (in the
/// app, while the background runs, or after an attempt the app abandoned)
/// stores another, and the attempt's outcome is no longer this device's.
Future<bool> sessionIsCurrent(SecretStore secrets, String token) async =>
    await secrets.session.read() == token;

/// Deletes the stored session if it is still [token]; one stored meanwhile
/// stays. Returns whether it deleted.
Future<bool> deleteSessionIf(SecretStore secrets, String token) async {
  if (!await sessionIsCurrent(secrets, token)) return false;
  await secrets.session.delete();
  return true;
}

/// Makes a pending key this device's: the key and its client id. The pending
/// key and `lastClientId` stay until [finishAdopted]: a failed rejoin is
/// retried by the next settle.
Future<SignedSession> adoptPending(
  AppSettings s,
  SecretStore secrets,
  SignedSession x,
  PendingKeyDto p,
) async {
  final account = x.account.copyWith(clientId: p.clientId, keyFormat: 2);
  await secrets.encryptionKey.write(p.key);
  s.account = account;
  return x.copyWith(account: account, key: p.key);
}

/// After the rejoin onto an adopted key's history: records the account and
/// drops the pending key.
Future<void> finishAdopted(
  AppSettings s,
  SecretStore secrets,
  SignedSession x,
) async {
  s.lastClientId = x.account.clientId;
  await secrets.pendingKey.delete();
}

/// Rejoins the account's history with the adopted session [x] (from
/// [adoptPending]), then [finishAdopted]. Throws the rejoin's error; the
/// pending key then stays, so the next settle rejoins again.
Future<RejoinDto> rejoinAdopted(
  EngineApi engine,
  AppSettings s,
  SecretStore secrets,
  SignedSession x,
) async {
  final r = await engine.rejoin(configOf(x));
  await finishAdopted(s, secrets, x);
  return r;
}

/// What a rejoin did with this device's changes: records it added one to, and
/// records that lost one (the account's is newer, or it deleted it).
typedef Replayed = ({int applied, int leftOut});

/// The result of one attempt. [synced]: it went through (the last-synced
/// time moves). [changed]: the engine changed. [applied]: how many of this
/// device's changes an adopted key's rejoin added, [leftOut] how many it left
/// out. [putBack]: how many changes the server had lost and this device put
/// back. [failure]: the error's kind or type, for a log line (never its message).
class Attempt {
  final SyncStatus status;
  final bool synced;
  final bool changed;
  final int applied;
  final int leftOut;
  final int putBack;

  /// With [SyncStatus.uploadPending]: the server the unfinished upload is
  /// for.
  final String? pendingUpload;
  final KeySettled? keySettled;
  final String? failure;

  const Attempt(
    this.status, {
    this.synced = false,
    this.changed = false,
    this.applied = 0,
    this.leftOut = 0,
    this.putBack = 0,
    this.pendingUpload,
    this.keySettled,
    this.failure,
  });

  Attempt _withSettled(KeySettled? k) => k == null
      ? this
      : Attempt(
          status,
          synced: synced,
          changed: changed,
          applied: applied,
          leftOut: leftOut,
          putBack: putBack,
          pendingUpload: pendingUpload,
          keySettled: k,
          failure: failure,
        );

  @override
  String toString() => 'Attempt(${status.name})';
}

/// What an attempt runs on. The app and the background task pass the same.
class SessionDeps {
  final EngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final Clock clock;

  /// Called once, before the first request.
  final void Function()? started;

  /// The WorkManager task: it never adopts a pending key (an adopt reads
  /// `rotationUnfinished`, and the app's next sync adopts).
  final bool background;

  const SessionDeps({
    required this.engine,
    required this.settings,
    required this.secrets,
    this.clock = const Clock(),
    this.started,
    this.background = false,
  });
}

/// One sync attempt. Never throws: every failure becomes a status. Makes no
/// request without a stored session, and never writes a session (it only
/// deletes one the server signed out). In the background
/// ([SessionDeps.background]) it never adopts a pending key either.
Future<Attempt> syncAttempt(SessionDeps deps) async {
  final s = deps.settings;
  try {
    // The other isolate (the app or the background run) may have joined,
    // signed in or out since this one last read the preferences.
    await s.reload();
    if (s.account == null) return const Attempt(SyncStatus.local);
    final start = await signedSession(s, deps.secrets);
    if (start == null) return const Attempt(SyncStatus.signedOut);
    final run = _Run(start);
    deps.started?.call();
    final now = deps.clock.now();
    if (moveCheckDue(s, now)) {
      final moved = await followSessionMove(
        deps.engine,
        s,
        deps.secrets,
        run.x,
        now,
      );
      if (moved != null) run.x = run.x.copyWith(server: moved);
    }
    try {
      return await _sessionSync(deps, run);
    } on VelvetException catch (e) {
      // `run.x` is the adopted session when a pending key was adopted: the
      // failure and the move check are judged against it.
      if (e.kind == 'sync_unreachable') {
        final moved = await followSessionMove(
          deps.engine,
          s,
          deps.secrets,
          run.x,
          now,
        );
        if (moved == null) {
          // The bridge answers "no move" for an unreachable server, so a
          // check beside a failed sync isn't counted as done.
          s.lastMoveCheck = null;
        } else {
          // Once: the new server is synced to now.
          run.x = run.x.copyWith(server: moved);
          try {
            return await _sessionSync(deps, run);
          } on Object catch (e2) {
            s.lastMoveCheck = null;
            return (await _failed(deps, run.x, e2))._withSettled(run.settled);
          }
        }
      }
      return (await _failed(deps, run.x, e))._withSettled(run.settled);
    } on Object catch (e) {
      return (await _failed(deps, run.x, e))._withSettled(run.settled);
    }
  } on Object catch (e) {
    // The secure store failed.
    return _otherFailure(e);
  }
}

/// One attempt's session (the adopted one once a pending key is adopted)
/// and how its pending key settled.
class _Run {
  SignedSession x;
  KeySettled? settled;
  _Run(this.x);
}

/// The attempt's requests: the pending key's settle, then the join or the
/// sync. Throws the request's error; [run] keeps the adopted session.
Future<Attempt> _sessionSync(SessionDeps deps, _Run run) async {
  final s = deps.settings;
  final engine = deps.engine;
  final pending = await deps.secrets.pendingKey.read();
  if (pending != null) {
    final me = await engine.me(run.x.server, run.x.token);
    switch (pendingOutcome(
      pending.clientId,
      pending.oldClientId,
      false,
      me.clientId,
    )) {
      case PendingOutcome.keep:
        return const Attempt(SyncStatus.rotationUnfinished);
      case PendingOutcome.drop:
        // A sign-out or sign-in meanwhile (an attempt the app abandoned):
        // the pending key may be the only copy of an account's new key.
        if (!await sessionIsCurrent(deps.secrets, run.x.token)) {
          return const Attempt(SyncStatus.signedOut);
        }
        await deps.secrets.pendingKey.delete();
        run.settled = KeySettled.dropped;
      case PendingOutcome.adopt:
        // The background never adopts: it would write the key and account
        // while the app may be signing in or out. The app's next sync does.
        if (deps.background) {
          return const Attempt(SyncStatus.rotationUnfinished);
        }
        // Nor does an attempt overtaken by a sign-out or sign-in: it would
        // write this account's key over another's.
        if (!await sessionIsCurrent(deps.secrets, run.x.token)) {
          return const Attempt(SyncStatus.signedOut);
        }
        run.x = await adoptPending(s, deps.secrets, run.x, pending);
        final r = await engine.rejoin(configOf(run.x));
        if (!await sessionIsCurrent(deps.secrets, run.x.token)) {
          return const Attempt(SyncStatus.signedOut);
        }
        await finishAdopted(s, deps.secrets, run.x);
        run.settled = KeySettled.adopted;
        return Attempt(
          SyncStatus.idle,
          synced: true,
          changed: r.changed,
          applied: r.applied,
          leftOut: r.leftOut,
          keySettled: KeySettled.adopted,
        );
    }
  }
  final x = run.x;
  final SyncResultDto result;
  if (s.lastClientId != x.account.clientId) {
    // An account stored without a join (signup with confirmation), or a
    // replica of another account.
    result = await engine.joinSession(configOf(x), s.lastClientId, null);
    // A sign-in meanwhile records its own join.
    if (await sessionIsCurrent(deps.secrets, x.token)) {
      s.lastClientId = x.account.clientId;
    }
  } else {
    result = await engine.syncSession(configOf(x));
  }
  return Attempt(
    SyncStatus.idle,
    synced: true,
    changed: result.changed,
    leftOut: result.leftOut,
    putBack: result.putBack,
    keySettled: run.settled,
  );
}

/// The status of a failed attempt (the CLI's `sync_error`).
Future<Attempt> _failed(SessionDeps deps, SignedSession x, Object e) async {
  if (e is! VelvetException) return _otherFailure(e);
  switch (e.kind) {
    case 'signed_out':
      // The key and the tasks stay; a session stored meanwhile stays too.
      await deleteSessionIf(deps.secrets, x.token);
      return const Attempt(SyncStatus.signedOut);
    case 'sync_rejected':
      return _rejectedWhy(deps, x);
    case 'sync_unreachable':
      return const Attempt(SyncStatus.offline);
    case 'upload_pending':
      return Attempt(
        SyncStatus.uploadPending,
        pendingUpload: await _pendingUpload(deps.engine),
      );
    case 'account' when e.code == 'account_disabled':
      return const Attempt(SyncStatus.disabled);
  }
  // The core's join and rejoin refusals: a join that needs a mode, and a
  // rejoin onto a server without the account's tasks (offer the upload).
  if (e.code == 'choose_join') return const Attempt(SyncStatus.historyMismatch);
  if (e.code == 'no_tasks') return const Attempt(SyncStatus.unknownAccount);
  final status = statusFor(e.kind);
  return Attempt(status, failure: status == SyncStatus.error ? e.kind : null);
}

/// Why the session route refused (the CLI's `rejected_why`): asks `me`.
Future<Attempt> _rejectedWhy(SessionDeps deps, SignedSession x) async {
  final MeDto me;
  try {
    me = await deps.engine.me(x.server, x.token);
  } on VelvetException catch (e) {
    if (e.kind == 'email_unconfirmed') {
      return const Attempt(SyncStatus.emailUnconfirmed);
    }
    if (e.kind == 'account' && e.code == 'account_disabled') {
      return const Attempt(SyncStatus.disabled);
    }
    if (e.kind == 'signed_out') {
      await deleteSessionIf(deps.secrets, x.token);
      return const Attempt(SyncStatus.signedOut);
    }
    return const Attempt(SyncStatus.rejected);
  } on Object {
    return const Attempt(SyncStatus.rejected);
  }
  if (me.clientId != x.account.clientId) {
    // This device's own replacement, committed while this attempt ran on the
    // old client id: the next app sync adopts it.
    final pending = await deps.secrets.pendingKey.read();
    if (pending != null && pending.clientId == me.clientId) {
      return const Attempt(SyncStatus.rotationUnfinished);
    }
    // The key was replaced on another device: sign in again with the new one.
    // Or the server was restored to before it was.
    try {
      if (await deps.engine.knowsAccount(me.clientId, x.account.clientId)) {
        deps.settings.serverRestored = true;
      }
    } on VelvetException {
      // Only the words for it are lost.
    }
    await deleteSessionIf(deps.secrets, x.token);
    return const Attempt(SyncStatus.signedOut);
  }
  return const Attempt(SyncStatus.rejected);
}

/// A failure that isn't the server's answer: being offline for a socket or
/// a timeout, else an error. Only the type is kept, never the text (it could
/// carry a secret).
Attempt _otherFailure(Object e) {
  if (e is IOException || e is TimeoutException) {
    return const Attempt(SyncStatus.offline);
  }
  if (e is VelvetException) {
    return Attempt(statusFor(e.kind), failure: e.kind);
  }
  return Attempt(SyncStatus.error, failure: e.runtimeType.toString());
}

Future<String?> _pendingUpload(EngineApi engine) async {
  try {
    return await engine.pendingUpload();
  } on Object {
    return null;
  }
}

/// The status of an error kind (the web's `syncStatusFor`); an unknown kind
/// is an error.
SyncStatus statusFor(String kind) => switch (kind) {
  // Never an error to the person: offline, last synced unchanged.
  'sync_unreachable' => SyncStatus.offline,
  'sync_rejected' => SyncStatus.rejected,
  'unknown_account' => SyncStatus.unknownAccount,
  'history_mismatch' => SyncStatus.historyMismatch,
  'upload_pending' => SyncStatus.uploadPending,
  'signed_out' => SyncStatus.signedOut,
  'rotation_in_progress' => SyncStatus.rotationInProgress,
  'email_unconfirmed' => SyncStatus.emailUnconfirmed,
  'update_required' => SyncStatus.updateRequired,
  _ => SyncStatus.error,
};

/// The outcome of [settleAborted].
sealed class AbortSettled {
  const AbortSettled();
}

/// The rotation was cancelled; [dropped]: this device's pending key went.
class AbortCancelled extends AbortSettled {
  final bool dropped;
  const AbortCancelled({required this.dropped});
}

/// The replacement had gone through: the pending key was adopted.
class AbortAdopted extends AbortSettled {
  final Replayed replayed;
  const AbortAdopted(this.replayed);
}

/// After a successful `rotate/abort` (the server runs it after any commit
/// still in flight, so `me` is final): settles this device's pending key.
/// One whose replacement went through is adopted ([adopt], as a sync's
/// settle: the key, then the rejoin; it returns what that did); any
/// other is dropped. No pending key: cancelled.
Future<AbortSettled> settleAborted(
  AppSettings s,
  SecretStore secrets,
  SignedSession x, {
  required Future<MeDto> Function(String server, String token) me,
  required Future<Replayed> Function(SignedSession x, PendingKeyDto p) adopt,
}) async {
  final p = await secrets.pendingKey.read();
  if (p == null) return const AbortCancelled(dropped: false);
  final now = await me(x.server, x.token);
  if (pendingOutcome(p.clientId, p.oldClientId, true, now.clientId) ==
      PendingOutcome.adopt) {
    return AbortAdopted(await adopt(x, p));
  }
  await secrets.pendingKey.delete();
  return const AbortCancelled(dropped: true);
}

/// "Use on this device only". A signed-in device is refused (sign out
/// first: throws [StateError]). A signed-out device with an account forgets
/// it ([forgetAccount]); its pending key stays. Every task stays, local
/// only.
Future<void> chooseLocalOnly(AppSettings s, SecretStore secrets) async {
  if (s.account != null) {
    if (await secrets.session.read() != null) {
      throw StateError(
        'This device is signed in: sign out before choosing local only',
      );
    }
    return forgetAccount(s, secrets, dropPending: false);
  }
  s.mode = DeviceMode.local;
}

/// The device keeps its tasks, local only, and forgets its account: the
/// session, the key, the server and the account's last client id.
/// [dropPending] (the account was deleted) also drops a pending key of this
/// account; one of another account always stays (it may be the only copy of
/// that account's new key, and a sign-in to it picks it up).
Future<void> forgetAccount(
  AppSettings s,
  SecretStore secrets, {
  required bool dropPending,
}) async {
  final account = s.account;
  final pk = await secrets.pendingKey.read();
  final ours =
      pk != null &&
      account != null &&
      (pk.clientId == account.clientId || pk.oldClientId == account.clientId);
  if (dropPending && ours) await secrets.pendingKey.delete();
  await secrets.session.delete();
  await secrets.encryptionKey.delete();
  s.account = null;
  s.serverUrl = null;
  s.lastClientId = null;
  s.lastMoveCheck = null;
  s.movedNotice = null;
  s.mode = DeviceMode.local;
}

// ---- server moves ----

/// How often the server is asked whether it moved, besides after an
/// unreachable sync.
const moveCheckEvery = Duration(days: 1);

/// Whether the daily move check is due (never done, over a day ago, or in
/// the future: the clock moved back).
bool moveCheckDue(AppSettings settings, DateTime now) {
  final last = settings.lastMoveCheck;
  if (last == null) return true;
  final at = DateTime.fromMillisecondsSinceEpoch(last);
  return at.isAfter(now) || now.difference(at) >= moveCheckEvery;
}

/// Asks the session's server whether it moved. On a move, saves the new
/// server and the one-time notice, and returns the new server. A check that
/// threw is no move, and is not counted as done; so is one whose session
/// was replaced meanwhile (it writes nothing: the server may be another
/// account's now).
Future<String?> followSessionMove(
  EngineApi engine,
  AppSettings settings,
  SecretStore secrets,
  SignedSession x,
  DateTime now,
) async {
  final String? found;
  try {
    found = await engine.checkMovedSession(configOf(x));
  } on Object {
    return null;
  }
  if (!await sessionIsCurrent(secrets, x.token)) return null;
  settings.lastMoveCheck = now.millisecondsSinceEpoch;
  if (found == null || found == x.server) return null;
  settings.serverUrl = found;
  settings.movedNotice = hostOf(found);
  return found;
}
