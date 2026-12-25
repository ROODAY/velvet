import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/account_service.dart';
import 'package:velvet/src/account/session_sync.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

const server = 'https://tasks.example.com/sync';
const id = '11111111-1111-4111-8111-111111111111';
const newId = '22222222-2222-4222-8222-222222222222';
const other = '33333333-3333-4333-8333-333333333333';
final key = 'k' * 43;
final newKey = 'n' * 43;
final token = 't' * 43;
const password = 'correct horse';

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

final pendingKey = PendingKeyDto(clientId: newId, oldClientId: id, key: newKey);

/// A signed-in device: a [FakeEngineApi], in-memory secrets, a real
/// [SyncController] and the [AccountService] under test.
class Rig {
  final FakeEngineApi engine = FakeEngineApi();
  final FakeClock clock = FakeClock(DateTime(2026, 12, 11, 12));
  late final AppSettings settings;
  late final MemorySecretBackend backend;
  late final SecretStore secrets;
  late final SyncController sync;
  late final SignIn signIn;
  late final AccountService service;
}

Future<Rig> rig({bool session = true, PendingKeyDto? pending}) async {
  final r = Rig();
  SharedPreferences.setMockInitialValues({
    'account': account.encode(),
    'serverUrl': server,
    'lastClientId': id,
    'lastMoveCheck': r.clock
        .now()
        .subtract(const Duration(hours: 1))
        .millisecondsSinceEpoch,
  });
  r.settings = await AppSettings.load();
  r.backend = MemorySecretBackend({
    if (session) 'session': token,
    'encryptionKey': key,
  });
  r.secrets = SecretStore(r.backend);
  if (pending != null) await r.secrets.pendingKey.write(pending);
  r.backend.log.clear();
  r.sync = SyncController(r.engine, r.settings, r.secrets, r.clock);
  r.signIn = SignIn(
    engine: r.engine,
    settings: r.settings,
    secrets: r.secrets,
    deviceName: () async => 'Velvet on test',
  );
  r.service = AccountService(
    engine: r.engine,
    settings: r.settings,
    secrets: r.secrets,
    sync: r.sync,
    signIn: r.signIn,
    clock: r.clock,
  );
  return r;
}

/// Lets the sync the op asked for run.
Future<void> settle() => pumpEventQueue();

void main() {
  test('sign out keeps the tasks and the key', () async {
    final r = await rig();
    await r.service.signOut(removeData: false);
    await settle();
    expect(r.engine.callsTo('logout').single.args['token'], token);
    expect(r.backend.values.containsKey('session'), isFalse);
    expect(r.backend.values['encryptionKey'], key);
    expect(r.engine.callsTo('clear'), isEmpty);
    expect(r.settings.account, account);
    expect(r.settings.mode, DeviceMode.synced);
    // The sync it asked for reads signed out, without a request.
    expect(r.sync.status, SyncStatus.signedOut);
    expect(r.engine.callsTo('syncSession'), isEmpty);
  });

  test('sign out survives a failed logout', () async {
    final r = await rig();
    r.engine.fail('logout', const VelvetException('sync_unreachable', 'x'));
    r.settings.lastUid = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
    await r.service.signOut(removeData: false);
    expect(r.backend.values.containsKey('session'), isFalse);
    // Plain sign-out keeps the tasks, so it keeps whose they are.
    expect(r.settings.lastUid, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa');
  });

  test('sign out and remove data clears everything', () async {
    final r = await rig(pending: pendingKey);
    r.settings.movedNotice = 'new.example.com';
    r.settings.lastUid = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
    r.settings.lastEmail = 'a@example.test';
    r.settings.addDraft = const NewTaskDto(
      list: ListKeyDto.myTasks(),
      title: 'Call mum',
      details: '',
      starred: false,
      tags: [],
    );
    await r.service.signOut(removeData: true);
    await settle();
    expect(r.engine.callsTo('logout'), hasLength(1));
    expect(r.engine.callsTo('clear'), hasLength(1));
    expect(r.backend.values, isEmpty);
    expect(r.settings.account, isNull);
    expect(r.settings.serverUrl, isNull);
    expect(r.settings.lastClientId, isNull);
    expect(r.settings.lastUid, isNull);
    expect(r.settings.lastEmail, isNull);
    expect(r.settings.lastMoveCheck, isNull);
    expect(r.settings.movedNotice, isNull);
    expect(r.settings.addDraft, isNull);
    expect(r.settings.mode, DeviceMode.welcome);
    expect(r.sync.status, SyncStatus.local);
  });

  test('account state carries no secret', () async {
    final r = await rig(pending: pendingKey);
    final s = (await r.service.account())!;
    expect(s.server, server);
    expect(s.email, 'a@example.test');
    expect(s.clientId, id);
    expect(s.keyFormat, 2);
    expect(s.signedIn, isTrue);
    expect(s.syncedBefore, isTrue);
    expect(s.pendingKey, isTrue);
    final all = [
      s.toString(),
      s.server,
      s.email,
      s.clientId,
      '${s.keyFormat}',
    ].join(' ');
    expect(all, isNot(contains(token)));
    expect(all, isNot(contains(key)));
    expect(all, isNot(contains(newKey)));

    await r.service.signOut(removeData: false);
    expect((await r.service.account())!.signedIn, isFalse);
  });

  test('no account is no account state', () async {
    final r = await rig();
    r.settings.account = null;
    expect(await r.service.account(), isNull);
  });

  test('show key needs the password', () async {
    final r = await rig();
    r.engine.fail(
      'checkPassword',
      const VelvetException('account', 'wrong', code: 'wrong_password'),
    );
    await expectLater(
      r.service.showKey('wrong'),
      throwsA(
        isA<VelvetException>().having((e) => e.code, 'code', 'wrong_password'),
      ),
    );
    expect(r.engine.callsTo('keyWords'), isEmpty);

    final shown = await r.service.showKey(password);
    expect(r.engine.callsTo('checkPassword').last.args['password'], password);
    expect(shown.raw, key);
    expect(shown.words, 'words of $key');
    expect(shown.toString(), isNot(contains(key)));
  });

  test('a signed-out device gets signed_out and makes no request', () async {
    final r = await rig(session: false);
    await expectLater(
      r.service.me(),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'signed_out'),
      ),
    );
    expect(r.engine.accountCalls, isEmpty);
  });

  test('a signed_out answer deletes the session', () async {
    final r = await rig();
    r.engine.fail('sessions', const VelvetException('signed_out', 'gone'));
    await expectLater(r.service.sessions(), throwsA(isA<VelvetException>()));
    await settle();
    expect(r.backend.values.containsKey('session'), isFalse);
    expect(r.backend.values['encryptionKey'], key);
    expect(r.sync.status, SyncStatus.signedOut);
  });

  test('rotate done adopts the key and reports applied changes', () async {
    final r = await rig();
    r.engine.answer('me', me(id));
    r.engine.answer('rotatePrepare', pendingKey);
    r.engine.answer('rotateCommit', const CommittedDto.done(keyFormat: 2));
    r.engine.answer(
      'rejoin',
      const RejoinDto(changed: true, applied: 3, leftOut: 1),
    );
    final out = await r.service.rotateKey(password);
    expect(out, isA<RotateDone>());
    final done = out as RotateDone;
    expect(done.words, 'words of $newKey');
    expect(done.replayed, (applied: 3, leftOut: 1));
    expect(done.earlier, isFalse);
    expect(done.toString(), isNot(contains(newKey)));
    expect(r.engine.callsTo('checkPassword'), hasLength(1));
    expect(r.engine.callsTo('rotateCommit').single.clientId, newId);
    expect(r.engine.callsTo('rejoin').single.clientId, newId);
    expect(r.backend.values['encryptionKey'], newKey);
    expect(r.settings.account!.clientId, newId);
    expect(r.settings.lastClientId, newId);
    expect(await r.secrets.pendingKey.read(), isNull);
    // The pending key was stored before the commit.
    expect(
      r.backend.log.indexOf('write:pendingKey'),
      lessThan(r.backend.log.indexOf('write:encryptionKey')),
    );
    await settle();
    expect(r.engine.callsTo('syncSession').single.clientId, newId);
  });

  test(
    'rotate unknown keeps the pending key and reads rotation_unfinished',
    () async {
      final r = await rig();
      r.engine.answer('me', me(id));
      r.engine.answer('rotatePrepare', pendingKey);
      r.engine.answer(
        'rotateCommit',
        const CommittedDto.unknown(
          error: BridgeError(kind: 'sync_unreachable', message: 'offline'),
        ),
      );
      final out = await r.service.rotateKey(password);
      expect(out, isA<RotateUnknown>());
      expect(await r.secrets.pendingKey.read(), isNotNull);
      expect(r.backend.values['encryptionKey'], key);
      expect(r.settings.account!.clientId, id);
      // The sync it asked for settles nothing yet: the server still says id.
      r.engine.answer('me', me(id));
      await settle();
      expect(r.sync.status, SyncStatus.rotationUnfinished);
    },
  );

  test('rotate dropped deletes the pending key and throws', () async {
    final r = await rig();
    r.engine.answer('me', me(id));
    r.engine.answer('rotatePrepare', pendingKey);
    r.engine.answer(
      'rotateCommit',
      const CommittedDto.dropped(
        error: BridgeError(
          kind: 'account',
          message: 'refused',
          code: 'rotation_conflict',
        ),
      ),
    );
    await expectLater(
      r.service.rotateKey(password),
      throwsA(
        isA<VelvetException>()
            .having((e) => e.kind, 'kind', 'account')
            .having((e) => e.code, 'code', 'rotation_conflict'),
      ),
    );
    expect(await r.secrets.pendingKey.read(), isNull);
    expect(r.backend.values['encryptionKey'], key);
    expect(r.settings.account!.clientId, id);
  });

  test('rotate settles an earlier pending key that went through', () async {
    final r = await rig(pending: pendingKey);
    r.engine.answer('me', me(newId));
    final out = await r.service.rotateKey(password) as RotateDone;
    expect(out.earlier, isTrue);
    expect(out.words, 'words of $newKey');
    expect(r.engine.callsTo('rotatePrepare'), isEmpty);
    expect(r.backend.values['encryptionKey'], newKey);
    expect(await r.secrets.pendingKey.read(), isNull);
  });

  test('rotate refuses when the key was replaced elsewhere', () async {
    final r = await rig();
    r.engine.answer('me', me(other));
    await expectLater(
      r.service.rotateKey(password),
      throwsA(
        isA<VelvetException>().having(
          (e) => e.message,
          'message',
          'This account now uses a different encryption key. A signed-in '
              'device shows it.',
        ),
      ),
    );
    expect(r.engine.callsTo('rotatePrepare'), isEmpty);
  });

  test('rotate abort settles an adopted replacement', () async {
    final r = await rig(pending: pendingKey);
    r.engine.answer('me', me(newId));
    r.engine.answer(
      'rejoin',
      const RejoinDto(changed: true, applied: 2, leftOut: 1),
    );
    final out = await r.service.rotateAbort(password);
    expect(out, isA<AbortAdopted>());
    expect((out as AbortAdopted).replayed, (applied: 2, leftOut: 1));
    expect(r.engine.callsTo('rotateAbort').single.args['password'], password);
    expect(r.backend.values['encryptionKey'], newKey);
    expect(r.settings.account!.clientId, newId);
    expect(await r.secrets.pendingKey.read(), isNull);
  });

  test('rotate abort drops a cancelled replacement', () async {
    final r = await rig(pending: pendingKey);
    r.engine.answer('me', me(id));
    final out = await r.service.rotateAbort(password);
    expect(out, isA<AbortCancelled>());
    expect((out as AbortCancelled).dropped, isTrue);
    expect(await r.secrets.pendingKey.read(), isNull);
    expect(r.backend.values['encryptionKey'], key);
  });

  test('delete account leaves the device local with its tasks', () async {
    final r = await rig(pending: pendingKey);
    await r.service.deleteAccount(password);
    await settle();
    expect(r.engine.callsTo('deleteAccount').single.args['password'], password);
    expect(r.engine.callsTo('clear'), isEmpty);
    expect(r.backend.values, isEmpty);
    expect(r.settings.account, isNull);
    expect(r.settings.serverUrl, isNull);
    expect(r.settings.mode, DeviceMode.local);
    expect(r.sync.status, SyncStatus.local);
  });

  test('a refused delete keeps the account', () async {
    final r = await rig();
    r.engine.fail(
      'deleteAccount',
      const VelvetException('account', 'wrong', code: 'wrong_password'),
    );
    await expectLater(r.service.deleteAccount('x'), throwsA(anything));
    expect(r.settings.account, account);
    expect(r.backend.values['session'], token);
  });

  test('created token carries server, client id and key format', () async {
    final r = await rig();
    r.engine.answer(
      'createToken',
      const NewTokenDto(token: 'agent-secret', id: 7),
    );
    final t = await r.service.createToken('agent', [
      'read',
    ], const TokenExpiryDto.days(30));
    expect(t.token, 'agent-secret');
    expect(t.id, 7);
    expect(t.server, server);
    expect(t.clientId, id);
    expect(t.keyFormat, 2);
    expect(t.toString(), isNot(contains('agent-secret')));
  });

  test('set up Taskwarrior creates a never-expiring sync token', () async {
    final r = await rig();
    r.engine.fail(
      'checkPassword',
      const VelvetException('account', 'wrong', code: 'wrong_password'),
    );
    await expectLater(
      r.service.setUpTaskwarrior('wrong'),
      throwsA(
        isA<VelvetException>().having((e) => e.code, 'code', 'wrong_password'),
      ),
    );
    expect(r.engine.callsTo('createToken'), isEmpty);

    r.engine.answer(
      'createToken',
      const NewTokenDto(token: 'tw-secret', id: 9),
    );
    final out = await r.service.setUpTaskwarrior(password);
    expect(r.engine.callsTo('checkPassword').last.args['password'], password);
    final made = r.engine.callsTo('createToken').single;
    expect(made.args['token'], token);
    expect(made.args['name'], 'Taskwarrior');
    expect(made.args['scopes'], isEmpty);
    expect(made.args['expiry'], const TokenExpiryDto.never());
    final asked = r.engine.callsTo('taskwarriorSettings').single;
    expect(asked.server, server);
    expect(asked.clientId, id);
    expect(asked.args['token'], 'tw-secret');
    expect(asked.args['key'], key);
    expect(out.tokenId, 9);
    expect(out.settings.serverUrl, '$server/s/tw-secret/');
    expect(out.settings.clientId, id);
    expect(out.settings.encryptionSecret, key);
  });

  test('pair code carries the key and the time it was received', () async {
    final r = await rig();
    final p = await r.service.pairCode();
    expect(
      p.code,
      'velvettasks://pair?server=$server&grant=fake-grant&key=$key',
    );
    expect(p.receivedAt, r.clock.now());
    expect(p.toString(), isNot(contains(key)));
  });

  test('resolve rejoin returns what it added and left out', () async {
    final r = await rig();
    r.engine.answer(
      'rejoin',
      const RejoinDto(changed: true, applied: 4, leftOut: 1),
    );
    expect(await r.service.resolveSession(JoinModeDto.rejoin), (
      applied: 4,
      leftOut: 1,
    ));
    expect(await r.service.resolveSession(JoinModeDto.merge), (
      applied: 0,
      leftOut: 0,
    ));
    final join = r.engine.callsTo('joinSession').single;
    expect(join.args['mode'], JoinModeDto.merge);
  });

  test('choose local only refuses a signed-in device', () async {
    final r = await rig();
    await expectLater(r.service.chooseLocalOnly(), throwsStateError);
    final s = await rig(session: false);
    await s.service.chooseLocalOnly();
    expect(s.settings.mode, DeviceMode.local);
  });

  test('an op runs with sync held', () async {
    final r = await rig();
    var syncsDuring = -1;
    r.engine.answer('joinSession', (FakeCall _) {
      unawaited(r.sync.syncNow());
      syncsDuring = r.engine.callsTo('syncSession').length;
      return const SyncResultDto(changed: true, putBack: 0, leftOut: 0);
    });
    await r.service.resolveSession(JoinModeDto.merge);
    expect(r.engine.callsTo('syncSession'), isEmpty);
    await settle();
    expect(syncsDuring, 0);
    expect(r.engine.callsTo('syncSession'), hasLength(1));
  });

  test('a second op while one runs is busy', () async {
    final r = await rig();
    final gate = Completer<void>();
    r.engine.answer('joinSession', (FakeCall _) async {
      await gate.future;
      return const SyncResultDto(changed: false, putBack: 0, leftOut: 0);
    });
    final first = r.service.resolveSession(JoinModeDto.merge);
    await settle();
    await expectLater(
      r.service.showKey(password),
      throwsA(isA<VelvetException>().having((e) => e.code, 'code', 'busy')),
    );
    gate.complete();
    await first;
  });

  test('a sign-in op that ends done asks for a sync', () async {
    final r = await rig(session: false);
    final step = await r.service.signInOp(() async {
      await r.secrets.session.write(token);
      return const DoneStep(0);
    });
    expect(step, const DoneStep(0));
    await settle();
    expect(r.engine.callsTo('syncSession'), hasLength(1));
  });
}
