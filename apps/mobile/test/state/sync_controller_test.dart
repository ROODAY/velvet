import 'dart:async';
import 'dart:io';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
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

  /// [mode] synced is a signed-in account ([session] false: signed out).
  Future<void> init({
    required DeviceMode mode,
    bool session = true,
    String? server = oldServer,
    bool moveCheckDue = false,
    SecretBackend? secretBackend,
    Duration debounce = const Duration(seconds: 2),
    Duration resumeRetry = const Duration(seconds: 5),
  }) async {
    final synced = mode == DeviceMode.synced;
    final withAccount = synced;
    SharedPreferences.setMockInitialValues({
      if (!synced) 'mode': mode.name,
      if (withAccount) 'account': account.encode(),
      if (withAccount) 'lastClientId': accountId,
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
    });
    secrets = SecretStore(secretBackend ?? backend);
    sync = SyncController(
      engine,
      settings,
      secrets,
      clock,
      debounce: debounce,
      resumeRetry: resumeRetry,
    );
  }

  /// Syncs through the session.
  int get syncs => engine.callsTo('syncSession').length;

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
  String? server = oldServer,
  bool moveCheckDue = false,
}) async {
  final r = Rig();
  await r.init(
    mode: mode,
    session: session,
    server: server,
    moveCheckDue: moveCheckDue,
  );
  return r;
}

void main() {
  hangGuardTests();
  moveTests();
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

  group('resume retry', () {
    test('an unreachable resume sync retries once after 5 s', () async {
      final r = await rig(DeviceMode.synced);
      r.engine.fail(
        'syncSession',
        const VelvetException('sync_unreachable', 'down'),
      );
      fakeAsync((fa) {
        r.sync.onResume();
        fa.flushMicrotasks();
        expect(r.syncs, 1);
        expect(r.sync.status, SyncStatus.offline);
        fa.elapse(const Duration(seconds: 4));
        fa.flushMicrotasks();
        expect(r.syncs, 1);
        fa.elapse(const Duration(seconds: 1));
        fa.flushMicrotasks();
        expect(r.syncs, 2);
        // Never chained: the retry failing does not start another.
        fa.elapse(const Duration(seconds: 50));
        fa.flushMicrotasks();
        expect(r.syncs, 2);
        r.sync.onPause();
      });
    });

    test("a successful resume sync doesn't retry", () async {
      final r = await rig(DeviceMode.synced);
      fakeAsync((fa) {
        r.sync.onResume();
        fa.flushMicrotasks();
        fa.elapse(const Duration(seconds: 30));
        fa.flushMicrotasks();
        expect(r.syncs, 1);
        r.sync.onPause();
      });
    });

    test('the retry is cancelled by a pause and by dispose', () async {
      final r = await rig(DeviceMode.synced);
      r.engine.fail(
        'syncSession',
        const VelvetException('sync_unreachable', 'down'),
      );
      fakeAsync((fa) {
        r.sync.onResume();
        fa.flushMicrotasks();
        r.sync.onPause();
        fa.elapse(const Duration(seconds: 10));
        fa.flushMicrotasks();
        expect(r.syncs, 1);
        r.sync.onResume();
        fa.flushMicrotasks();
        expect(r.syncs, 2);
        r.sync.dispose();
        fa.elapse(const Duration(seconds: 10));
        fa.flushMicrotasks();
        expect(r.syncs, 2);
      });
    });

    test('only a resume sync retries, not the interval or an edit', () async {
      final r = await rig(DeviceMode.synced);
      await r.sync.syncNow();
      r.engine.fail(
        'syncSession',
        const VelvetException('sync_unreachable', 'down'),
      );
      fakeAsync((fa) {
        r.sync.syncNow(reason: 'push');
        fa.flushMicrotasks();
        fa.elapse(const Duration(seconds: 10));
        fa.flushMicrotasks();
        expect(r.syncs, 2);
      });
    });
  });

  test('the interval makes no request while signed out', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.fail('syncSession', const VelvetException('signed_out', 'gone'));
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
      const VelvetException('sync_unreachable', 'down'),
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
    Future<SyncStatus> after(VelvetException e, [void Function()? more]) async {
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
      ),
    );
    expect(
      await after(const VelvetException('sync_rejected', 'no')),
      SyncStatus.rejected,
    );
    expect(
      await after(
        const VelvetException('invalid_input', 'no', code: 'no_tasks'),
      ),
      SyncStatus.unknownAccount,
    );
    expect(
      await after(const VelvetException('history_mismatch', 'no')),
      SyncStatus.historyMismatch,
    );
    expect(
      await after(const VelvetException('rotation_in_progress', 'no')),
      SyncStatus.rotationInProgress,
    );
    expect(
      await after(
        const VelvetException('account', 'no', code: 'account_disabled'),
      ),
      SyncStatus.disabled,
    );
    expect(
      await after(
        const VelvetException('sync_rejected', 'no'),
        () => r.engine.fail(
          'me',
          const VelvetException('email_unconfirmed', 'confirm'),
        ),
      ),
      SyncStatus.emailUnconfirmed,
    );
    expect(
      await after(const VelvetException('corrupt', 'bad')),
      SyncStatus.error,
    );
  });

  test('non_legacy_error_sets_error_and_does_not_throw', () async {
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
    r.engine.syncResult = const SyncResultDto(
      changed: true,
      putBack: 0,
      leftOut: 0,
    );
    await r.sync.syncNow();
    await Future<void>.delayed(Duration.zero);
    expect(n, 1);
  });

  test('an adopted key is told once, with its changes', () async {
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
        ),
      )
      ..answer(
        'rejoin',
        const RejoinDto(changed: true, applied: 3, leftOut: 1),
      );
    var changed = 0;
    r.sync.synced.listen((_) => changed++);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.sync.lastSynced, r.clock.now());
    expect(r.sync.takeKeySettled(), KeySettled.adopted);
    expect(r.sync.takeKeySettled(), isNull);
    expect(r.sync.takeReplayed(), (applied: 3, leftOut: 1));
    expect(r.sync.takeReplayed(), isNull);
    await Future<void>.delayed(Duration.zero);
    expect(changed, 1);
  });

  test('upload_pending names the server and offers the offer', () async {
    final r = await rig(DeviceMode.synced);
    r.engine
      ..pendingUploadResult = newServer
      ..fail('syncSession', const VelvetException('upload_pending', 'no'));
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.uploadPending);
    expect(r.sync.mismatchOffer, isTrue);
    expect(r.sync.unfinishedUploadTo, newServer);
  });

  test('the mismatch offer stays up while a later sync runs', () async {
    final r = await rig(DeviceMode.synced);
    const mismatch = VelvetException('history_mismatch', 'no');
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
        const VelvetException('sync_unreachable', 'down'),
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
        ..fail('syncSession', const VelvetException('sync_unreachable', 'down'))
        ..answer('checkMovedSession', newServer);
      await r.sync.syncNow();
      expect(r.moveChecked, [oldServer]);
      expect(r.sessionServers, [oldServer, newServer]);
      expect(r.settings.serverUrl, newServer);
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.takeMovedNotice(), 'new.example.com');
    },
  );

  test('what this device put back is told once', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.syncResult = const SyncResultDto(
      changed: false,
      putBack: 2,
      leftOut: 0,
    );
    var told = 0;
    r.sync.addListener(() => told = r.sync.takePutBack());
    await r.sync.syncNow();
    expect(told, 2);
    expect(r.sync.takePutBack(), 0);
  });

  test('another refusal runs no move check', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.fail(
      'syncSession',
      const VelvetException('history_mismatch', 'no'),
    );
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.historyMismatch);
    expect(r.moveChecked, isEmpty);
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
    r.engine.syncResult = const SyncResultDto(
      changed: true,
      putBack: 0,
      leftOut: 0,
    );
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
