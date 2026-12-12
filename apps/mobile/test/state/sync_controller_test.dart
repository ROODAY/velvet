import 'dart:async';
import 'dart:io';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/account/session_sync.dart' show syncWithServer;
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

const oldServer = 'https://tasks.example.com/sync';
const newServer = 'https://new.example.com/sync';
const accountId = 'uuid-1';
const account = AccountRecord(
  email: 'a@example.test',
  clientId: accountId,
  keyFormat: 2,
);

class Rig {
  final FakeEngineApi engine = FakeEngineApi();
  late final AppSettings settings;
  late final MemorySecretBackend backend;
  late final SecretStore secrets;
  late final SyncController sync;
  final FakeClock clock = FakeClock(DateTime(2026, 12, 3, 12));

  /// [mode] synced is a signed-in account ([session] false: signed out), or
  /// with [legacy] a 0.3.x `prio1:` key and no account.
  Future<void> init({
    required DeviceMode mode,
    bool session = true,
    String? legacy,
    String? server = oldServer,
    bool moveCheckDue = false,
    SecretBackend? secretBackend,
    Duration debounce = const Duration(seconds: 2),
  }) async {
    final synced = mode == DeviceMode.synced;
    final withAccount = synced && legacy == null;
    SharedPreferences.setMockInitialValues({
      if (!synced) 'mode': mode.name,
      if (withAccount) 'account': account.encode(),
      if (withAccount) 'lastClientId': accountId,
      if (legacy != null) 'hasLegacyKey': true,
      'serverUrl': ?server,
      // Checked an hour ago unless the test wants the daily check.
      if (!moveCheckDue)
        'lastMoveCheck': clock
            .now()
            .subtract(const Duration(hours: 1))
            .millisecondsSinceEpoch,
    });
    settings = await AppSettings.load();
    backend = MemorySecretBackend({
      if (withAccount && session) 'session': 'token',
      if (withAccount) 'encryptionKey': 'key',
      'prioKey': ?legacy,
    });
    secrets = SecretStore(settings, secretBackend ?? backend);
    sync = SyncController(engine, settings, secrets, clock, debounce: debounce);
  }

  /// Syncs through the session, or the legacy key's.
  int get syncs =>
      engine.callsTo('syncSession').length +
      engine.calls.where((c) => c == 'sync').length;

  /// The servers of the session syncs, in order.
  List<String?> get sessionServers => [
    for (final c in engine.callsTo('syncSession')) c.server,
  ];

  List<String?> get moveChecked => [
    for (final c in engine.callsTo('checkMovedSession')) c.server,
  ];
}

Future<Rig> rig(
  DeviceMode mode, {
  bool session = true,
  String? legacy,
  String? server = oldServer,
  bool moveCheckDue = false,
}) async {
  final r = Rig();
  await r.init(
    mode: mode,
    session: session,
    legacy: legacy,
    server: server,
    moveCheckDue: moveCheckDue,
  );
  return r;
}

/// A 0.3.x device: a legacy key, no account (until Task 10).
Future<Rig> legacyRig({bool moveCheckDue = false}) =>
    rig(DeviceMode.synced, legacy: 'prio1:k', moveCheckDue: moveCheckDue);

void main() {
  hangGuardTests();
  moveTests();
  legacyTests();
  test('local_mode_never_syncs', () async {
    final r = await rig(DeviceMode.local);
    fakeAsync((fa) {
      r.sync.onResume();
      r.sync.onLocalEdit();
      r.sync.syncNow();
      fa.elapse(const Duration(minutes: 5));
      expect(r.syncs, 0);
      expect(r.sync.status, SyncStatus.local);
    });
  });

  test('edit_debounces_to_one_sync', () async {
    final r = await rig(DeviceMode.synced);
    fakeAsync((fa) {
      r.sync.onLocalEdit();
      fa.elapse(const Duration(milliseconds: 500));
      r.sync.onLocalEdit();
      fa.elapse(const Duration(milliseconds: 500));
      r.sync.onLocalEdit();
      fa.elapse(const Duration(milliseconds: 1999));
      expect(r.syncs, 0);
      fa.elapse(const Duration(milliseconds: 2));
      fa.flushMicrotasks();
      expect(r.syncs, 1);
    });
  });

  test('interval_only_in_foreground', () async {
    final r = await rig(DeviceMode.synced);
    fakeAsync((fa) {
      r.sync.onResume();
      fa.flushMicrotasks();
      final afterResume = r.syncs; // the resume sync itself
      fa.elapse(const Duration(seconds: 60));
      fa.flushMicrotasks();
      expect(r.syncs, afterResume + 1);
      fa.elapse(const Duration(seconds: 60));
      fa.flushMicrotasks();
      expect(r.syncs, afterResume + 2);
      r.sync.onPause();
      fa.elapse(const Duration(minutes: 10));
      fa.flushMicrotasks();
      expect(r.syncs, afterResume + 2);
    });
  });

  test('the interval makes no request while signed out', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.fail('syncSession', const PrioException('signed_out', 'gone'));
    fakeAsync((fa) {
      r.sync.onResume();
      fa.flushMicrotasks();
      expect(r.sync.status, SyncStatus.signedOut);
      expect(r.backend.values.containsKey('session'), isFalse);
      final before = r.engine.calls.length;
      fa.elapse(const Duration(minutes: 10));
      fa.flushMicrotasks();
      r.sync.onLocalEdit();
      fa.elapse(const Duration(seconds: 5));
      fa.flushMicrotasks();
      expect(r.engine.calls.length, before);
      expect(r.sync.status, SyncStatus.signedOut);
      r.sync.onPause();
    });
  });

  test('unreachable_sync_is_quiet_and_retries', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    final last = r.sync.lastSynced;
    expect(last, isNotNull);
    r.clock.set(DateTime(2026, 12, 3, 13));
    r.engine.fail(
      'syncSession',
      const PrioException('sync_unreachable', 'down'),
    );
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.offline);
    expect(r.sync.lastSynced, last);
    expect(r.syncs, 2);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.syncs, 3);
    expect(r.sync.lastSynced, DateTime(2026, 12, 3, 13));
  });

  test('refusals_set_their_status', () async {
    final r = await rig(DeviceMode.synced);
    Future<SyncStatus> after(PrioException e, [void Function()? more]) async {
      r.engine.fail('syncSession', e);
      more?.call();
      await r.sync.syncNow();
      return r.sync.status;
    }

    r.engine.answer(
      'me',
      const MeDto(
        email: 'a@example.test',
        emailVerified: true,
        clientId: accountId,
        keyFormat: 2,
        allowTaskwarrior: false,
      ),
    );
    expect(
      await after(const PrioException('sync_rejected', 'no')),
      SyncStatus.rejected,
    );
    expect(
      await after(const PrioException('invalid_input', 'no', code: 'no_tasks')),
      SyncStatus.unknownAccount,
    );
    expect(
      await after(const PrioException('history_mismatch', 'no')),
      SyncStatus.historyMismatch,
    );
    expect(
      await after(const PrioException('rotation_in_progress', 'no')),
      SyncStatus.rotationInProgress,
    );
    expect(
      await after(
        const PrioException('account', 'no', code: 'account_disabled'),
      ),
      SyncStatus.disabled,
    );
    expect(
      await after(
        const PrioException('sync_rejected', 'no'),
        () => r.engine.fail(
          'me',
          const PrioException('email_unconfirmed', 'confirm'),
        ),
      ),
      SyncStatus.emailUnconfirmed,
    );
    expect(
      await after(const PrioException('corrupt', 'bad')),
      SyncStatus.error,
    );
  });

  test('non_prio_error_sets_error_and_does_not_throw', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failNextRaw = Exception('platform said prio1:secret');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.error);

    final r2 = Rig();
    await r2.init(
      mode: DeviceMode.synced,
      secretBackend: ThrowingSecretBackend(),
    );
    await r2.sync.syncNow();
    expect(r2.sync.status, SyncStatus.error);
    expect(r2.syncs, 0);
  });

  test('join_holds_syncs', () async {
    final r = Rig();
    await r.init(
      mode: DeviceMode.synced,
      debounce: const Duration(milliseconds: 10),
    );
    await r.sync.holdForJoin(() async {
      r.sync.onLocalEdit();
      await Future<void>.delayed(const Duration(milliseconds: 60));
      await r.sync.syncNow();
      expect(r.syncs, 0);
    });
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(r.syncs, 1, reason: 'the held edit syncs once the hold ends');
  });

  test('a first sync joins and sets last client id', () async {
    final r = await rig(DeviceMode.synced);
    r.settings.lastClientId = null;
    await r.sync.syncNow();
    expect(r.engine.callsTo('joinSession'), hasLength(1));
    expect(r.settings.lastClientId, accountId);
    expect(r.sync.status, SyncStatus.idle);
  });

  test('synced stream emits only when something changed', () async {
    final r = await rig(DeviceMode.synced);
    var n = 0;
    r.sync.synced.listen((_) => n++);
    await r.sync.syncNow();
    r.engine.syncResult = const SyncResultDto(changed: true);
    await r.sync.syncNow();
    await Future<void>.delayed(Duration.zero);
    expect(n, 1);
  });

  test('an adopted key is told once, with its applied changes', () async {
    final r = await rig(DeviceMode.synced);
    await r.secrets.pendingKey.write(
      const PendingKeyDto(clientId: 'uuid-2', oldClientId: accountId, key: 'n'),
    );
    r.engine
      ..answer(
        'me',
        const MeDto(
          email: 'a@example.test',
          emailVerified: true,
          clientId: 'uuid-2',
          keyFormat: 2,
          allowTaskwarrior: false,
        ),
      )
      ..answer('rejoin', const RejoinDto(changed: true, applied: 3));
    var changed = 0;
    r.sync.synced.listen((_) => changed++);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.sync.lastSynced, r.clock.now());
    expect(r.sync.takeKeySettled(), KeySettled.adopted);
    expect(r.sync.takeKeySettled(), isNull);
    expect(r.sync.takeApplied(), 3);
    expect(r.sync.takeApplied(), isNull);
    await Future<void>.delayed(Duration.zero);
    expect(changed, 1);
  });

  test('upload_pending names the server and offers the offer', () async {
    final r = await rig(DeviceMode.synced);
    r.engine
      ..pendingUploadResult = newServer
      ..fail('syncSession', const PrioException('upload_pending', 'no'));
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.uploadPending);
    expect(r.sync.mismatchOffer, isTrue);
    expect(r.sync.unfinishedUploadTo, newServer);
  });

  test('the mismatch offer stays up while a later sync runs', () async {
    final r = await rig(DeviceMode.synced);
    const mismatch = PrioException('history_mismatch', 'no');
    r.engine.fail('syncSession', mismatch);
    await r.sync.syncNow();
    expect(r.sync.mismatchOffer, isTrue);
    final gate = Completer<void>();
    r.engine.answer('syncSession', (_) async {
      await gate.future;
      throw mismatch;
    });
    final run = r.sync.syncNow();
    await Future<void>.delayed(Duration.zero);
    expect(r.sync.status, SyncStatus.syncing);
    expect(r.sync.mismatchOffer, isTrue);
    gate.complete();
    await run;
    expect(r.sync.mismatchOffer, isTrue);
    await r.sync.syncNow();
    expect(r.sync.mismatchOffer, isFalse, reason: 'a good sync ends it');
  });
}

void moveTests() {
  test(
    'a scripted move saves the new server and raises the notice once',
    () async {
      final r = await rig(DeviceMode.synced, moveCheckDue: true);
      r.engine.answer('checkMovedSession', newServer);
      await r.sync.syncNow();
      expect(r.moveChecked, [oldServer]);
      expect(r.settings.serverUrl, newServer);
      expect(r.sessionServers, [newServer]);
      expect(r.settings.lastMoveCheck, r.clock.now().millisecondsSinceEpoch);
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.takeMovedNotice(), 'new.example.com');
      expect(r.sync.takeMovedNotice(), isNull);
      // Within a day there is no second check, so no second notice.
      await r.sync.syncNow();
      expect(r.moveChecked, [oldServer]);
      expect(r.sync.takeMovedNotice(), isNull);
    },
  );

  test('the check is skipped within a day and runs after it', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.syncNow();
    expect(r.moveChecked, isEmpty);
    r.clock.set(r.clock.now().add(const Duration(hours: 22)));
    await r.sync.syncNow();
    expect(r.moveChecked, isEmpty);
    r.clock.set(r.clock.now().add(const Duration(hours: 1)));
    await r.sync.syncNow();
    expect(r.moveChecked, [oldServer]);
    expect(r.syncs, 3);
  });

  test(
    'an unreachable server answers no move; the failed sync clears the mark',
    () async {
      final r = await rig(DeviceMode.synced, moveCheckDue: true);
      r.engine.fail(
        'syncSession',
        const PrioException('sync_unreachable', 'down'),
      );
      await r.sync.syncNow();
      expect(r.sync.status, SyncStatus.offline);
      expect(r.settings.lastMoveCheck, isNull);
      await r.sync.syncNow();
      // Asked before and after the failed sync, then again before the next.
      expect(r.moveChecked, hasLength(3));
    },
  );

  test(
    'an unreachable sync runs the check; a move found then syncs there',
    () async {
      final r = await rig(DeviceMode.synced);
      r.engine
        ..fail('syncSession', const PrioException('sync_unreachable', 'down'))
        ..answer('checkMovedSession', newServer);
      await r.sync.syncNow();
      expect(r.moveChecked, [oldServer]);
      expect(r.sessionServers, [oldServer, newServer]);
      expect(r.settings.serverUrl, newServer);
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.takeMovedNotice(), 'new.example.com');
    },
  );

  test('another refusal runs no move check', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.fail('syncSession', const PrioException('history_mismatch', 'no'));
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.historyMismatch);
    expect(r.moveChecked, isEmpty);
  });
}

/// A 0.3.x device's key still syncs as before, until Task 10.
void legacyTests() {
  test('a legacy key syncs with the server setting', () async {
    final r = await legacyRig();
    r.engine.keyClientIdResult = (_) => 'uuid-9';
    await r.sync.syncNow();
    expect(r.engine.syncServers, [oldServer]);
    expect(r.engine.accountCalls, isEmpty);
    expect(r.sync.status, SyncStatus.idle);
    expect(r.settings.lastClientId, 'uuid-9');
  });

  test('a legacy key without a server: no sync and no request', () async {
    final r = Rig();
    await r.init(
      mode: DeviceMode.synced,
      legacy: 'prio1:k',
      server: null,
      moveCheckDue: true,
    );
    await r.sync.syncNow();
    expect(r.syncs, 0);
    expect(r.engine.moveChecked, isEmpty);
    expect(r.sync.status, SyncStatus.error);
  });

  test(
    'a legacy sync error runs the check; a move found then syncs there',
    () async {
      final r = await legacyRig();
      r.engine.failSyncNext = const PrioException('sync_rejected', 'gone');
      r.engine.checkMovedResult = (s) => s == oldServer ? newServer : null;
      await r.sync.syncNow();
      expect(r.engine.moveChecked, [oldServer]);
      expect(r.engine.syncServers, [oldServer, newServer]);
      expect(r.settings.serverUrl, newServer);
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.takeMovedNotice(), 'new.example.com');
    },
  );

  test(
    'resolveMismatch rejoins the stored key and server with the mode',
    () async {
      final r = await legacyRig();
      r.engine.keyClientIdResult = (_) => 'uuid-1';
      r.engine.failSyncNext = const PrioException('history_mismatch', 'no');
      await r.sync.syncNow();
      r.engine.syncResult = const SyncResultDto(changed: true);
      var changed = 0;
      r.sync.synced.listen((_) => changed++);
      await r.sync.resolveMismatch(JoinModeDto.keepRemote);
      expect(r.engine.joinArgs.single, (
        server: oldServer,
        key: 'prio1:k',
        lastClientId: 'uuid-1',
        mode: JoinModeDto.keepRemote,
      ));
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.mismatchOffer, isFalse);
      expect(r.sync.lastSynced, r.clock.now());
      await Future<void>.delayed(Duration.zero);
      expect(changed, 1);
    },
  );

  test('a failed resolveMismatch throws and keeps the offer', () async {
    final r = await legacyRig();
    r.engine.failSyncNext = const PrioException('history_mismatch', 'no');
    await r.sync.syncNow();
    r.engine.failJoinNext = const PrioException('sync_unreachable', 'down');
    await expectLater(
      r.sync.resolveMismatch(JoinModeDto.merge),
      throwsA(isA<PrioException>()),
    );
    expect(r.sync.mismatchOffer, isTrue);
  });

  test('probe uses the stored key\'s account', () async {
    final r = await legacyRig();
    r.engine.probeResult = (_) => ServerProbeDto.noData;
    expect(await r.sync.probe(newServer), ServerProbeDto.noData);
    expect(r.engine.probedServers, [newServer]);
  });

  // The core rebuilds the replica before it uploads, so an upload that fails
  // part way must never be followed by a plain sync to the old server.
  test('a failed upload is retried to the new server, never synced to the '
      'old one', () async {
    final r = await legacyRig(moveCheckDue: true);
    r.engine.failUploadNext = const PrioException('sync_unreachable', 'down');
    await expectLater(
      r.sync.uploadTo(newServer),
      throwsA(isA<PrioException>()),
    );
    expect(r.settings.serverUrl, newServer);
    expect(r.settings.pendingUpload, isTrue);
    expect(r.sync.pendingUploadTo, newServer);

    // Still failing: the next sync retries the upload only.
    r.engine.failUploadNext = const PrioException('sync_unreachable', 'down');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.offline);
    expect(r.engine.uploadServers, [newServer, newServer]);
    expect(r.engine.syncServers, isEmpty);
    expect(r.engine.moveChecked, isEmpty);
    expect(r.settings.pendingUpload, isTrue);

    // Then it goes through, and syncing is plain again.
    await r.sync.syncNow();
    expect(r.engine.uploadServers, [newServer, newServer, newServer]);
    expect(r.settings.pendingUpload, isFalse);
    expect(r.sync.status, SyncStatus.idle);
    await r.sync.syncNow();
    expect(r.engine.syncServers, [newServer]);
  });

  test('the background path retries a pending upload the same way', () async {
    final r = await legacyRig(moveCheckDue: true);
    r.settings
      ..serverUrl = newServer
      ..pendingUpload = true;
    // The new server has data by now: the core refuses; that is the error.
    r.engine.failUploadNext = const PrioException(
      'invalid_input',
      'invalid input: this server already has data for your account',
    );
    await expectLater(
      syncWithServer(r.engine, r.settings, 'prio1:k', r.clock.now()),
      throwsA(
        isA<PrioException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );
    expect(r.engine.uploadServers, [newServer]);
    expect(r.engine.syncServers, isEmpty, reason: 'no fallback to any sync');
    expect(r.settings.pendingUpload, isTrue);
  });

  test('a legacy upload_pending names the server', () async {
    final r = await legacyRig();
    r.engine.pendingUploadResult = newServer;
    r.engine.failSyncNext = const PrioException('upload_pending', 'no');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.uploadPending);
    expect(r.sync.unfinishedUploadTo, newServer);
    expect(
      uploadPendingText(r.sync.unfinishedUploadTo),
      "This device's upload to new.example.com hasn't finished. Retry it, or "
      "use the server's tasks.",
    );
  });

  test('setServer ends a pending upload and syncs there', () async {
    final r = await legacyRig();
    r.settings.pendingUpload = true;
    await r.sync.setServer(newServer);
    expect(r.settings.pendingUpload, isFalse);
    expect(r.settings.serverUrl, newServer);
    expect(r.engine.syncServers, [newServer]);
  });
}

// A sync that never answers must not block a join, its hold or later syncs
// for ever, and is being offline, not an error.
void hangGuardTests() {
  test('sync_timeout_is_offline_not_error', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.gate = Completer<void>(); // sync waits for ever
    var ran = false;
    fakeAsync((fa) {
      r.sync.syncNow(); // in flight, never ends
      fa.flushMicrotasks();
      r.sync.holdForJoin(() async => ran = true);
      fa.elapse(const Duration(minutes: 4));
      fa.flushMicrotasks();
    });
    expect(ran, isTrue);
    expect(r.sync.status, SyncStatus.offline);
    expect(r.sync.lastSynced, isNull);
    // Nothing is left in flight or held: the next sync runs.
    r.engine.gate = null;
    final before = r.syncs;
    await r.sync.syncNow();
    expect(r.syncs, before + 1);
    expect(r.sync.status, SyncStatus.idle);
  });

  test('late_abandoned_sync_does_not_overwrite_state', () async {
    final r = await rig(DeviceMode.synced);
    final gate = Completer<void>();
    r.engine.gate = gate;
    r.engine.syncResult = const SyncResultDto(changed: true);
    var emitted = 0;
    r.sync.synced.listen((_) => emitted++);
    fakeAsync((fa) {
      r.sync.syncNow();
      fa.flushMicrotasks();
      fa.elapse(const Duration(minutes: 4));
      fa.flushMicrotasks();
      expect(r.sync.status, SyncStatus.offline);
      // The abandoned run now finishes.
      gate.complete();
      fa.flushMicrotasks();
    });
    await Future<void>.delayed(Duration.zero);
    expect(r.sync.status, SyncStatus.offline);
    expect(r.sync.lastSynced, isNull);
    expect(emitted, 0);
  });

  test('a_socket_failure_is_offline', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failNextRaw = const SocketException('down');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.offline);
  });
}
