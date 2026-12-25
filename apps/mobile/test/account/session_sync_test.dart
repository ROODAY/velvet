import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/session_sync.dart';
import 'package:velvet/src/background/background.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/reminders/reminder_scheduler.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/home/sync_indicator.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fake_reminders.dart';
import '../support/fakes.dart';

const server = 'https://tasks.example.com/sync';
const newServer = 'https://new.example.com/sync';
const id = '11111111-1111-4111-8111-111111111111';
const newId = '22222222-2222-4222-8222-222222222222';
const other = '33333333-3333-4333-8333-333333333333';
final key = 'k' * 43;
final newKey = 'n' * 43;
final token = 't' * 43;

VelvetException err(String kind, {String? message, String? code}) =>
    VelvetException(kind, message ?? kind, code: code);

MeDto me(String clientId, {int keyFormat = 2}) => MeDto(
  email: 'a@example.test',
  emailVerified: true,
  clientId: clientId,
  keyFormat: keyFormat,
);

const account = AccountRecord(
  email: 'a@example.test',
  clientId: id,
  keyFormat: 2,
);

/// A signed-in device over a [FakeEngineApi] and in-memory secrets.
class Rig {
  final FakeEngineApi engine = FakeEngineApi();
  final FakeClock clock = FakeClock(DateTime(2026, 12, 11, 12));
  late final AppSettings settings;
  late final MemorySecretBackend backend;
  late final SecretStore secrets;
  final List<String> started = [];

  SessionDeps get deps => SessionDeps(
    engine: engine,
    settings: settings,
    secrets: secrets,
    clock: clock,
    started: () => started.add('started'),
  );

  /// Every account and session request, as `method clientId@server`.
  List<String> get log => [
    for (final c in engine.accountCalls)
      '${c.method} ${c.clientId ?? '-'}@${c.server ?? '-'}',
  ];
}

Future<Rig> rig({
  bool hasAccount = true,
  bool session = true,
  bool encryptionKey = true,
  String? lastClientId = id,
  PendingKeyDto? pending,
  bool moveCheckDue = false,
}) async {
  final r = Rig();
  SharedPreferences.setMockInitialValues({
    if (hasAccount) 'account': account.encode(),
    'serverUrl': server,
    'lastClientId': ?lastClientId,
    if (!moveCheckDue)
      'lastMoveCheck': r.clock
          .now()
          .subtract(const Duration(hours: 1))
          .millisecondsSinceEpoch,
  });
  r.settings = await AppSettings.load();
  r.backend = MemorySecretBackend({
    if (session) 'session': token,
    if (encryptionKey) 'encryptionKey': key,
  });
  r.secrets = SecretStore(r.backend);
  if (pending != null) {
    await r.secrets.pendingKey.write(pending);
    r.backend.log.clear();
  }
  return r;
}

final pendingKey = PendingKeyDto(clientId: newId, oldClientId: id, key: newKey);

void main() {
  group('syncAttempt', () {
    test('no session is signed out without a request', () async {
      final r = await rig(session: false);
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.signedOut);
      expect(r.engine.calls, isEmpty);
      expect(r.started, isEmpty);
    });

    test('no account is local', () async {
      final r = await rig(hasAccount: false, session: false);
      expect((await syncAttempt(r.deps)).status, SyncStatus.local);
      expect(r.engine.calls, isEmpty);
    });

    test('a plain sync goes through the session', () async {
      final r = await rig();
      r.engine.syncResult = const SyncResultDto(
        changed: true,
        putBack: 0,
        leftOut: 0,
      );
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.idle);
      expect(a.synced, isTrue);
      expect(a.changed, isTrue);
      expect(r.log, ['syncSession $id@$server']);
      expect(r.started, ['started']);
      final cfg = r.engine.callsTo('syncSession').single.args['cfg'];
      expect(
        cfg,
        SessionConfigDto(
          server: server,
          token: token,
          clientId: id,
          key: key,
          keyFormat: 2,
        ),
      );
    });

    test(
      'signed_out deletes the session, keeps the key and stops requests',
      () async {
        final r = await rig();
        r.engine.fail('syncSession', err('signed_out'));
        expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
        expect(r.backend.values.containsKey('session'), isFalse);
        expect(r.backend.values['encryptionKey'], key);
        expect(r.settings.account, account);
        final before = r.engine.calls.length;
        expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
        expect(r.engine.calls.length, before, reason: 'no request after');
      },
    );

    test('rotation in progress is its own status', () async {
      final r = await rig();
      r.engine.fail('syncSession', err('rotation_in_progress'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.rotationInProgress);
    });

    test('rejected asks me: unconfirmed', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_rejected'))
        ..fail('me', err('email_unconfirmed'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.emailUnconfirmed);
      expect(r.backend.values['session'], token);
    });

    test('rejected asks me: disabled', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_rejected'))
        ..fail(
          'me',
          err(
            'account',
            message: 'This account is disabled.',
            code: 'account_disabled',
          ),
        );
      expect((await syncAttempt(r.deps)).status, SyncStatus.disabled);
    });

    test('rejected asks me: another client id signs out', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_rejected'))
        ..answer('me', me(other));
      expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
      expect(r.backend.values.containsKey('session'), isFalse);
      expect(r.backend.values['encryptionKey'], key);
    });

    test(
      'rejected asks me: a client id from before is a restored server',
      () async {
        final r = await rig();
        r.engine
          ..known = {other}
          ..fail('syncSession', err('sync_rejected'))
          ..answer('me', me(other));
        expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
        expect(r.deps.settings.serverRestored, isTrue);
        expect(
          syncText(SyncStatus.signedOut, restored: true),
          startsWith('Your server was restored'),
        );
      },
    );

    test('rejected asks me: the same account stays rejected', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_rejected'))
        ..answer('me', me(id));
      expect((await syncAttempt(r.deps)).status, SyncStatus.rejected);
      expect(r.backend.values['session'], token);
    });

    test('a disabled account is its own status', () async {
      final r = await rig();
      r.engine.fail('syncSession', err('account', code: 'account_disabled'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.disabled);
    });

    test('data from a newer Velvet is its own status', () async {
      final r = await rig();
      r.engine.fail('syncSession', err('update_required'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.updateRequired);
    });

    test('unreachable is offline', () async {
      final r = await rig();
      r.engine.fail('syncSession', err('sync_unreachable'));
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.offline);
      expect(a.synced, isFalse);
      // The move check after it found nothing; it isn't counted as done.
      expect(r.log, [
        'syncSession $id@$server',
        'checkMovedSession $id@$server',
      ]);
      expect(r.settings.lastMoveCheck, isNull);
    });

    test('upload_pending names the server', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('upload_pending'))
        ..pendingUploadResult = newServer;
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.uploadPending);
      expect(a.pendingUpload, newServer);
    });

    test('a pending key is adopted and rejoined', () async {
      final r = await rig(pending: pendingKey);
      r.engine
        ..answer('me', me(newId))
        ..answer(
          'rejoin',
          const RejoinDto(changed: true, applied: 2, leftOut: 1),
        );
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.idle);
      expect(a.synced, isTrue);
      expect(a.keySettled, KeySettled.adopted);
      expect(a.applied, 2);
      expect(a.leftOut, 1);
      expect(a.changed, isTrue);
      expect(r.log, ['me -@$server', 'rejoin $newId@$server']);
      final cfg =
          r.engine.callsTo('rejoin').single.args['cfg'] as SessionConfigDto;
      expect(cfg.key, newKey);
      expect(r.backend.values['encryptionKey'], newKey);
      expect(
        r.settings.account,
        const AccountRecord(
          email: 'a@example.test',
          clientId: newId,
          keyFormat: 2,
        ),
      );
      expect(r.settings.lastClientId, newId);
      expect(r.backend.values.containsKey('pendingKey'), isFalse);
    });

    test(
      'a rejoin refused after an adopt is judged against the adopted account',
      () async {
        final r = await rig(pending: pendingKey);
        r.engine
          ..answer('me', me(newId))
          ..fail('rejoin', err('sync_rejected'))
          ..answer('me', me(newId));
        expect((await syncAttempt(r.deps)).status, SyncStatus.rejected);
        expect(r.backend.values['session'], token);
        expect(r.settings.account?.clientId, newId);
      },
    );

    test(
      'an unreachable rejoin after an adopt checks the move with the new key',
      () async {
        final r = await rig(pending: pendingKey);
        r.engine
          ..answer('me', me(newId))
          ..fail('rejoin', err('sync_unreachable'));
        expect((await syncAttempt(r.deps)).status, SyncStatus.offline);
        final check = r.engine.callsTo('checkMovedSession').single;
        expect(check.clientId, newId);
        expect((check.args['cfg'] as SessionConfigDto).key, newKey);
      },
    );

    test(
      'a pending key whose rejoin failed is kept for the next try',
      () async {
        final r = await rig(pending: pendingKey);
        r.engine
          ..answer('me', me(newId))
          ..fail('rejoin', err('sync_unreachable'));
        expect((await syncAttempt(r.deps)).status, SyncStatus.offline);
        expect(await r.secrets.pendingKey.read(), pendingKey);
        expect(r.backend.values['encryptionKey'], newKey);
        expect(r.settings.lastClientId, id);
      },
    );

    test(
      'a pending key kept while the old id stands is rotation_unfinished',
      () async {
        final r = await rig(pending: pendingKey);
        r.engine.answer('me', me(id));
        expect(
          (await syncAttempt(r.deps)).status,
          SyncStatus.rotationUnfinished,
        );
        expect(r.log, ['me -@$server']);
        expect(r.backend.values.containsKey('pendingKey'), isTrue);
        expect(r.backend.values['encryptionKey'], key);
      },
    );

    test(
      'a pending key whose history has no tasks offers the upload',
      () async {
        final r = await rig(pending: pendingKey);
        r.engine
          ..answer('me', me(newId))
          ..fail('rejoin', err('invalid_input', code: 'no_tasks'));
        expect((await syncAttempt(r.deps)).status, SyncStatus.unknownAccount);
      },
    );

    test(
      "a pending key of a rotation that didn't go through is dropped, then it "
      'syncs',
      () async {
        final r = await rig(
          pending: PendingKeyDto(
            clientId: newId,
            oldClientId: other,
            key: newKey,
          ),
        );
        r.engine.answer('me', me(id));
        final a = await syncAttempt(r.deps);
        expect(a.status, SyncStatus.idle);
        expect(a.keySettled, KeySettled.dropped);
        expect(r.backend.values.containsKey('pendingKey'), isFalse);
        expect(r.log, ['me -@$server', 'syncSession $id@$server']);
      },
    );

    test(
      'a dropped pending key is reported even when the sync after it fails',
      () async {
        final r = await rig(
          pending: PendingKeyDto(
            clientId: newId,
            oldClientId: other,
            key: newKey,
          ),
        );
        r.engine
          ..answer('me', me(id))
          ..fail('syncSession', err('sync_unreachable'));
        final a = await syncAttempt(r.deps);
        expect(a.status, SyncStatus.offline);
        expect(a.keySettled, KeySettled.dropped);
      },
    );

    test('a first sync after signup joins', () async {
      final r = await rig(lastClientId: null);
      expect((await syncAttempt(r.deps)).status, SyncStatus.idle);
      expect(r.log, ['joinSession $id@$server']);
      final call = r.engine.callsTo('joinSession').single;
      expect(call.args['lastClientId'], isNull);
      expect(call.args['mode'], isNull);
      expect(r.settings.lastClientId, id);
    });

    test('says what this device put back', () async {
      final r = await rig();
      r.engine.syncResult = const SyncResultDto(
        changed: false,
        putBack: 2,
        leftOut: 1,
      );
      final a = await syncAttempt(r.deps);
      expect(a.synced, isTrue);
      expect(a.putBack, 2);
      expect(a.leftOut, 1);
    });

    test('a join that needs a choice is history_mismatch', () async {
      final r = await rig(lastClientId: other);
      r.engine.fail('joinSession', err('invalid_input', code: 'choose_join'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.historyMismatch);
      expect(r.settings.lastClientId, other);
    });

    test('an unknown failure is an error, by kind only', () async {
      final r = await rig();
      r.engine.fail('syncSession', err('corrupt', message: 'prio1:secret'));
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.error);
      expect(a.failure, 'corrupt');
      r.engine.fail('syncSession', Exception('platform said $token'));
      final b = await syncAttempt(r.deps);
      expect(b.status, SyncStatus.error);
      expect(b.failure, isNot(contains(token)));
    });

    test(
      'a move found before the sync saves the server and syncs there',
      () async {
        final r = await rig(moveCheckDue: true);
        r.engine.answer('checkMovedSession', newServer);
        final a = await syncAttempt(r.deps);
        expect(a.status, SyncStatus.idle);
        expect(r.log, [
          'checkMovedSession $id@$server',
          'syncSession $id@$newServer',
        ]);
        expect(r.settings.serverUrl, newServer);
        expect(r.settings.movedNotice, 'new.example.com');
        expect(r.settings.lastMoveCheck, r.clock.now().millisecondsSinceEpoch);
        // Within a day there is no second check.
        await syncAttempt(r.deps);
        expect(r.engine.callsTo('checkMovedSession'), hasLength(1));
      },
    );

    test('no move changes nothing but the check time', () async {
      final r = await rig(moveCheckDue: true);
      await syncAttempt(r.deps);
      expect(r.settings.serverUrl, server);
      expect(r.settings.movedNotice, isNull);
      expect(r.settings.lastMoveCheck, r.clock.now().millisecondsSinceEpoch);
    });

    test('a failed check is no move and is asked again next time', () async {
      final r = await rig(moveCheckDue: true);
      r.engine.fail('checkMovedSession', err('sync_unreachable'));
      expect((await syncAttempt(r.deps)).status, SyncStatus.idle);
      expect(r.settings.lastMoveCheck, isNull);
      await syncAttempt(r.deps);
      expect(r.engine.callsTo('checkMovedSession'), hasLength(2));
    });

    test('a move found after an unreachable sync is followed once', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_unreachable'))
        ..answer('checkMovedSession', newServer);
      final a = await syncAttempt(r.deps);
      expect(a.status, SyncStatus.idle);
      expect(r.log, [
        'syncSession $id@$server',
        'checkMovedSession $id@$server',
        'syncSession $id@$newServer',
      ]);
      expect(r.settings.serverUrl, newServer);
      expect(r.settings.movedNotice, 'new.example.com');

      // Unreachable at the new server too: offline, and no second check.
      final r2 = await rig();
      r2.engine
        ..fail('syncSession', err('sync_unreachable'))
        ..fail('syncSession', err('sync_unreachable'))
        ..answer('checkMovedSession', newServer)
        ..answer('checkMovedSession', 'https://third.example.com/sync');
      expect((await syncAttempt(r2.deps)).status, SyncStatus.offline);
      expect(r2.engine.callsTo('checkMovedSession'), hasLength(1));
      expect(r2.engine.callsTo('syncSession'), hasLength(2));
      expect(r2.settings.serverUrl, newServer);
      // Not counted as done: the next attempt asks again.
      expect(r2.settings.lastMoveCheck, isNull);
    });
  });

  group('an attempt overtaken by a sign-in', () {
    // The background run (or an app attempt abandoned at the sync limit)
    // holds the session it read at its start; the person signs out and in
    // meanwhile, storing another session.
    const otherServer = 'https://other.example.com/sync';
    final token2 = 'u' * 43;

    SessionDeps background(Rig r) => SessionDeps(
      engine: r.engine,
      settings: r.settings,
      secrets: r.secrets,
      clock: r.clock,
      background: true,
    );

    test('signed_out keeps a session stored meanwhile', () async {
      final r = await rig();
      r.engine.answer(
        'syncSession',
        (_) => r.backend
            .write('session', token2)
            .then<SyncResultDto>((_) => throw err('signed_out')),
      );
      expect((await syncAttempt(background(r))).status, SyncStatus.signedOut);
      expect(r.backend.values['session'], token2);
    });

    test('a refusal whose me is signed_out keeps a session stored '
        'meanwhile', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_rejected'))
        ..answer(
          'me',
          (_) => r.backend
              .write('session', token2)
              .then<MeDto>((_) => throw err('signed_out')),
        );
      await syncAttempt(background(r));
      expect(r.backend.values['session'], token2);
    });

    test(
      'a refusal with another id keeps a session stored meanwhile',
      () async {
        final r = await rig();
        r.engine
          ..fail('syncSession', err('sync_rejected'))
          ..answer(
            'me',
            (_) => r.backend
                .write('session', token2)
                .then<MeDto>((_) => me(other)),
          );
        await syncAttempt(background(r));
        expect(r.backend.values['session'], token2);
      },
    );

    test("a refusal after this device's own key replacement is "
        'rotation_unfinished, never a sign-out', () async {
      final r = await rig();
      // The app writes the pending key and commits the rotation while the
      // background's sync on the old client id is in flight.
      r.engine
        ..answer(
          'syncSession',
          (_) => r.secrets.pendingKey
              .write(pendingKey)
              .then<SyncResultDto>((_) => throw err('sync_rejected')),
        )
        ..answer('me', me(newId));
      expect(
        (await syncAttempt(background(r))).status,
        SyncStatus.rotationUnfinished,
      );
      expect(r.backend.values['session'], token);
      expect(await r.secrets.pendingKey.read(), pendingKey);
    });

    test('a move found on the old session writes nothing', () async {
      final r = await rig(moveCheckDue: true);
      r.engine.answer(
        'checkMovedSession',
        (_) => r.backend.write('session', token2).then<String?>((_) {
          r.settings.serverUrl = otherServer; // the new sign-in's server
          return newServer;
        }),
      );
      await syncAttempt(background(r));
      expect(r.settings.serverUrl, otherServer);
      expect(r.settings.movedNotice, isNull);
    });

    test('a move found after an unreachable sync on the old session writes '
        'nothing', () async {
      final r = await rig();
      r.engine
        ..fail('syncSession', err('sync_unreachable'))
        ..answer(
          'checkMovedSession',
          (_) => r.backend.write('session', token2).then<String?>((_) {
            r.settings.serverUrl = otherServer;
            return newServer;
          }),
        );
      expect((await syncAttempt(background(r))).status, SyncStatus.offline);
      expect(r.settings.serverUrl, otherServer);
      expect(r.settings.movedNotice, isNull);
      expect(r.engine.callsTo('syncSession'), hasLength(1));
    });

    test(
      "an app attempt overtaken before an adopt writes no key or account",
      () async {
        final r = await rig(pending: pendingKey);
        r.engine.answer(
          'me',
          (_) =>
              r.backend.write('session', token2).then<MeDto>((_) => me(newId)),
        );
        expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
        expect(r.backend.values['encryptionKey'], key);
        expect(r.settings.account, account);
        expect(r.engine.callsTo('rejoin'), isEmpty);
        expect(await r.secrets.pendingKey.read(), pendingKey);
        expect(r.backend.values['session'], token2);
      },
    );

    test('an app attempt overtaken during the rejoin keeps the pending key '
        'and the last client id', () async {
      final r = await rig(pending: pendingKey);
      r.engine
        ..answer('me', me(newId))
        ..answer(
          'rejoin',
          (_) => r.backend
              .write('session', token2)
              .then<RejoinDto>(
                (_) => const RejoinDto(changed: true, applied: 1, leftOut: 0),
              ),
        );
      expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
      expect(r.settings.lastClientId, id);
      expect(await r.secrets.pendingKey.read(), pendingKey);
    });

    test('an attempt overtaken before a drop keeps the pending key', () async {
      final p = PendingKeyDto(clientId: newId, oldClientId: other, key: newKey);
      final r = await rig(pending: p);
      r.engine.answer(
        'me',
        (_) => r.backend.write('session', token2).then<MeDto>((_) => me(id)),
      );
      expect((await syncAttempt(r.deps)).status, SyncStatus.signedOut);
      expect(await r.secrets.pendingKey.read(), p);
      expect(r.engine.callsTo('syncSession'), isEmpty);
    });

    test("a join on the old session doesn't record its client id", () async {
      final r = await rig(lastClientId: null);
      r.engine.answer(
        'joinSession',
        (_) => r.backend.write('session', token2).then<SyncResultDto>((_) {
          r.settings.lastClientId = other; // the new sign-in's join
          return const SyncResultDto(changed: false, putBack: 0, leftOut: 0);
        }),
      );
      await syncAttempt(background(r));
      expect(r.settings.lastClientId, other);
    });
  });

  test("an attempt reads the other isolate's last client id before choosing "
      'join or sync', () async {
    final r = await rig(lastClientId: null);
    // The background joined and recorded the id; this isolate's copy of
    // the preferences is stale.
    SharedPreferences.setMockInitialValues({
      'account': account.encode(),
      'serverUrl': server,
      'lastClientId': id,
      'lastMoveCheck': r.settings.lastMoveCheck!,
    });
    expect(r.settings.lastClientId, isNull);
    expect((await syncAttempt(r.deps)).status, SyncStatus.idle);
    expect(r.log, ['syncSession $id@$server']);
  });

  group('background', () {
    BackgroundContext context(Rig r) {
      // The background path reads the real clock, not the rig's pinned one,
      // so a check done an hour ago must be an hour before the real now.
      if (r.settings.lastMoveCheck != null) {
        r.settings.lastMoveCheck = DateTime.now()
            .subtract(const Duration(hours: 1))
            .millisecondsSinceEpoch;
      }
      return BackgroundContext(
        r.engine,
        r.settings,
        r.secrets,
        ReminderScheduler(r.engine, r.settings, FakeNotifier(), r.clock),
      );
    }

    test('background sync with no session makes no request', () async {
      final r = await rig(session: false, moveCheckDue: true);
      expect(r.settings.mode, DeviceMode.synced);
      await context(r).syncIfSynced();
      expect(r.engine.calls, isEmpty);
      expect(r.backend.log, isEmpty);
    });

    test('background sync goes through the session', () async {
      final r = await rig();
      await context(r).syncIfSynced();
      expect(r.log, ['syncSession $id@$server']);
    });

    test('background never adopts a pending key', () async {
      final r = await rig(pending: pendingKey);
      r.engine.answer('me', me(newId));
      await context(r).syncIfSynced();
      expect(
        r.backend.log,
        isEmpty,
        reason: 'no key, session or pending write',
      );
      expect(r.settings.account, account);
      expect(r.settings.lastClientId, id);
      expect(r.engine.callsTo('rejoin'), isEmpty);
      expect(await r.secrets.pendingKey.read(), pendingKey);
      // The app's next sync adopts it.
      r.engine.answer('me', me(newId));
      final a = await syncAttempt(r.deps);
      expect(a.keySettled, KeySettled.adopted);
    });

    test('background never stores a session', () async {
      // Every outcome of an attempt, as the background task runs it.
      final scripts = <String, void Function(FakeEngineApi)>{
        'idle': (_) {},
        'signed_out': (e) => e.fail('syncSession', err('signed_out')),
        'rejected, another id': (e) => e
          ..fail('syncSession', err('sync_rejected'))
          ..answer('me', me(other)),
        'rejected, signed out': (e) => e
          ..fail('syncSession', err('sync_rejected'))
          ..fail('me', err('signed_out')),
        'unconfirmed': (e) => e
          ..fail('syncSession', err('sync_rejected'))
          ..fail('me', err('email_unconfirmed')),
        'rejected': (e) => e
          ..fail('syncSession', err('sync_rejected'))
          ..answer('me', me(id)),
        'disabled': (e) =>
            e.fail('syncSession', err('account', code: 'account_disabled')),
        'offline': (e) => e.fail('syncSession', err('sync_unreachable')),
        'moved': (e) => e
          ..fail('syncSession', err('sync_unreachable'))
          ..answer('checkMovedSession', newServer),
        'rotation': (e) => e.fail('syncSession', err('rotation_in_progress')),
        'upload pending': (e) => e.fail('syncSession', err('upload_pending')),
        'mismatch': (e) =>
            e.fail('syncSession', err('invalid_input', code: 'choose_join')),
        'error': (e) => e.fail('syncSession', err('corrupt')),
      };
      final seen = <String>{};
      for (final MapEntry(key: name, value: script) in scripts.entries) {
        final r = await rig();
        script(r.engine);
        await context(r).syncIfSynced();
        seen.addAll(r.backend.log);
        expect(r.backend.log, everyElement('delete:session'), reason: name);
      }
      // The pending key's settles: the background never adopts (no write),
      // keeps it while the old id stands, and drops it for another id.
      for (final now in [newId, id, other]) {
        final r = await rig(
          pending: PendingKeyDto(clientId: newId, oldClientId: id, key: newKey),
        );
        r.engine.answer('me', me(now));
        await context(r).syncIfSynced();
        seen.addAll(r.backend.log);
      }
      expect(seen, isNot(contains('write:session')));
      expect(seen, isNot(contains('write:encryptionKey')));
      expect(seen.difference({'delete:session', 'delete:pendingKey'}), isEmpty);
    });
  });

  test('pendingOutcome follows the core', () {
    expect(pendingOutcome(newId, id, false, newId), PendingOutcome.adopt);
    expect(pendingOutcome(newId, id, false, id), PendingOutcome.keep);
    expect(pendingOutcome(newId, id, true, id), PendingOutcome.drop);
    expect(pendingOutcome(newId, id, false, other), PendingOutcome.drop);
    expect(pendingOutcome(newId, id, true, null), PendingOutcome.keep);
  });

  group('settleAborted', () {
    Future<(AbortSettled, List<String>, Rig)> run(
      PendingKeyDto? p,
      String now,
    ) async {
      final r = await rig(pending: p);
      final adopted = <String>[];
      final x = (await signedSession(r.settings, r.secrets))!;
      final out = await settleAborted(
        r.settings,
        r.secrets,
        x,
        me: (_, _) async => me(now),
        adopt: (_, p) async {
          adopted.add(p.clientId);
          return (applied: 3, leftOut: 1);
        },
      );
      return (out, adopted, r);
    }

    test('adopts a pending key whose replacement had gone through', () async {
      final (out, adopted, _) = await run(pendingKey, newId);
      expect(
        out,
        isA<AbortAdopted>().having((o) => o.replayed, 'replayed', (
          applied: 3,
          leftOut: 1,
        )),
      );
      expect(adopted, [newId]);
    });

    test('drops a pending key whose replacement never went through', () async {
      final (out, adopted, r) = await run(pendingKey, id);
      expect(
        out,
        isA<AbortCancelled>().having((o) => o.dropped, 'dropped', isTrue),
      );
      expect(adopted, isEmpty);
      expect(r.backend.values.containsKey('pendingKey'), isFalse);
    });

    test('without a pending key is a plain cancel', () async {
      final (out, _, _) = await run(null, id);
      expect(
        out,
        isA<AbortCancelled>().having((o) => o.dropped, 'dropped', isFalse),
      );
    });
  });

  group('local only', () {
    test('choosing it, or forgetting a signed-out account, makes the device '
        'local', () async {
      final r = await rig(
        hasAccount: false,
        session: false,
        encryptionKey: false,
      );
      expect(r.settings.mode, DeviceMode.welcome);
      await chooseLocalOnly(r.settings, r.secrets);
      expect(r.settings.mode, DeviceMode.local);

      final s = await rig(session: false);
      await forgetAccount(s.settings, s.secrets, dropPending: true);
      expect(s.settings.account, isNull);
      expect(s.settings.mode, DeviceMode.local);
    });

    test('is refused while signed in', () async {
      final r = await rig();
      await expectLater(
        chooseLocalOnly(r.settings, r.secrets),
        throwsA(isA<StateError>()),
      );
      expect(r.settings.mode, DeviceMode.synced);
      expect(r.backend.values['session'], token);
    });

    test('a signed-out device forgets its account and keeps its pending key, '
        'local', () async {
      final r = await rig(session: false, pending: pendingKey);
      await chooseLocalOnly(r.settings, r.secrets);
      expect(r.settings.mode, DeviceMode.local);
      expect(r.settings.account, isNull);
      expect(r.settings.serverUrl, isNull);
      expect(r.settings.lastClientId, isNull);
      expect(r.backend.values.keys, ['pendingKey']);
    });

    test("a deleted account's pending key goes with it", () async {
      final r = await rig(pending: pendingKey);
      await forgetAccount(r.settings, r.secrets, dropPending: true);
      expect(r.settings.mode, DeviceMode.local);
      expect(r.backend.values, isEmpty);
    });

    test('forgetting an account clears the move check and notice', () async {
      final r = await rig();
      r.settings.movedNotice = 'new.example.com';
      expect(r.settings.lastMoveCheck, isNotNull);
      await forgetAccount(r.settings, r.secrets, dropPending: false);
      expect(r.settings.lastMoveCheck, isNull);
      expect(r.settings.movedNotice, isNull);
    });

    test("forgetting an account keeps another account's pending key", () async {
      final r = await rig(
        session: false,
        pending: PendingKeyDto(
          clientId: newId,
          oldClientId: other,
          key: newKey,
        ),
      );
      await forgetAccount(r.settings, r.secrets, dropPending: true);
      expect(r.backend.values.keys, ['pendingKey']);
      expect(r.settings.account, isNull);
    });
  });
}
