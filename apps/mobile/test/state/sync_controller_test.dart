import 'dart:async';
import 'dart:io';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/key_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

class Rig {
  final FakeEngineApi engine = FakeEngineApi();
  late final AppSettings settings;
  late final SyncController sync;
  final FakeClock clock = FakeClock(DateTime(2026, 12, 3, 12));

  Future<void> init({
    required DeviceMode mode,
    String? key = 'prio1:k',
    String? server = oldServer,
    bool moveCheckDue = false,
  }) async {
    SharedPreferences.setMockInitialValues({
      'mode': mode.name,
      'serverUrl': ?server,
      // Checked an hour ago unless the test wants the daily check.
      if (!moveCheckDue)
        'lastMoveCheck': clock
            .now()
            .subtract(const Duration(hours: 1))
            .millisecondsSinceEpoch,
    });
    settings = await AppSettings.load();
    sync = SyncController(
      engine,
      settings,
      KeyStore(MemoryKeyBackend(key)),
      clock,
    );
  }

  int get syncs => engine.calls.where((c) => c == 'sync').length;
}

const oldServer = 'https://tasks.example.com/sync';
const newServer = 'https://new.example.com/sync';

Future<Rig> rig(
  DeviceMode mode, {
  String? key = 'prio1:k',
  String? server = oldServer,
  bool moveCheckDue = false,
}) async {
  final r = Rig();
  await r.init(
    mode: mode,
    key: key,
    server: server,
    moveCheckDue: moveCheckDue,
  );
  return r;
}

void main() {
  hangGuardTests();
  serverTests();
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

  test('unreachable_sync_is_quiet_and_retries', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    final last = r.sync.lastSynced;
    expect(last, isNotNull);
    r.clock.set(DateTime(2026, 12, 3, 13));
    r.engine.failNext = const PrioException('sync_unreachable', 'down');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.offline);
    expect(r.sync.lastSynced, last);
    expect(r.syncs, 2);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.syncs, 3);
    expect(r.sync.lastSynced, DateTime(2026, 12, 3, 13));
  });

  test('rejected_is_an_error', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failNext = const PrioException('sync_rejected', 'no');
    r.settings.lastMoveCheck = r.clock
        .now()
        .millisecondsSinceEpoch; // a failed sync clears it
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.rejected);
    r.engine.failNext = const PrioException('unknown_account', 'no');
    r.settings.lastMoveCheck = r.clock
        .now()
        .millisecondsSinceEpoch; // a failed sync clears it
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.unknownAccount);
    r.engine.failNext = const PrioException('history_mismatch', 'no');
    r.settings.lastMoveCheck = r.clock
        .now()
        .millisecondsSinceEpoch; // a failed sync clears it
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.historyMismatch);
    r.engine.failNext = const PrioException('corrupt', 'bad');
    r.settings.lastMoveCheck = r.clock
        .now()
        .millisecondsSinceEpoch; // a failed sync clears it
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.error);
  });

  test('non_prio_error_sets_error_and_does_not_throw', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failNextRaw = Exception('platform said prio1:secret');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.error);

    final r2 = Rig();
    SharedPreferences.setMockInitialValues({
      'mode': 'synced',
      'serverUrl': oldServer,
    });
    r2.settings = await AppSettings.load();
    r2.sync = SyncController(
      r2.engine,
      r2.settings,
      KeyStore(ThrowingKeyBackend()),
      r2.clock,
    );
    await r2.sync.syncNow();
    expect(r2.sync.status, SyncStatus.error);
    expect(r2.syncs, 0);
  });

  test('join_holds_syncs', () async {
    final r = Rig();
    SharedPreferences.setMockInitialValues({
      'mode': 'synced',
      'serverUrl': oldServer,
      'lastMoveCheck': r.clock.now().millisecondsSinceEpoch,
    });
    r.settings = await AppSettings.load();
    r.sync = SyncController(
      r.engine,
      r.settings,
      KeyStore(MemoryKeyBackend('prio1:k')),
      r.clock,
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

  test('success_sets_last_client_id', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.keyClientIdResult = (_) => 'uuid-9';
    expect(r.settings.lastClientId, isNull);
    await r.sync.syncNow();
    expect(r.settings.lastClientId, 'uuid-9');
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
}

void serverTests() {
  test('syncs with the server setting', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.syncNow();
    expect(r.engine.syncServers, [oldServer]);
    expect(r.sync.status, SyncStatus.idle);
  });

  test('no server: no sync and no request', () async {
    final r = await rig(DeviceMode.synced, server: null, moveCheckDue: true);
    await r.sync.syncNow();
    expect(r.syncs, 0);
    expect(r.engine.moveChecked, isEmpty);
    expect(r.sync.status, SyncStatus.error);
  });

  test(
    'a scripted move saves the new server and raises the notice once',
    () async {
      final r = await rig(DeviceMode.synced, moveCheckDue: true);
      r.engine.checkMovedResult = (s) => s == oldServer ? newServer : null;
      await r.sync.syncNow();
      expect(r.engine.moveChecked, [oldServer]);
      expect(r.settings.serverUrl, newServer);
      expect(r.engine.syncServers, [newServer]);
      expect(r.settings.lastMoveCheck, r.clock.now().millisecondsSinceEpoch);
      expect(r.sync.status, SyncStatus.idle);
      expect(r.sync.takeMovedNotice(), 'new.example.com');
      expect(r.sync.takeMovedNotice(), isNull);
      // Within a day there is no second check, so no second notice.
      await r.sync.syncNow();
      expect(r.engine.moveChecked, [oldServer]);
      expect(r.sync.takeMovedNotice(), isNull);
    },
  );

  test('no move changes nothing but the check time', () async {
    final r = await rig(DeviceMode.synced, moveCheckDue: true);
    await r.sync.syncNow();
    expect(r.engine.moveChecked, [oldServer]);
    expect(r.settings.serverUrl, oldServer);
    expect(r.engine.syncServers, [oldServer]);
    expect(r.settings.lastMoveCheck, r.clock.now().millisecondsSinceEpoch);
    expect(r.sync.takeMovedNotice(), isNull);
  });

  test('the check is skipped within a day and runs after it', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.syncNow();
    expect(r.engine.moveChecked, isEmpty);
    r.clock.set(r.clock.now().add(const Duration(hours: 22)));
    await r.sync.syncNow();
    expect(r.engine.moveChecked, isEmpty);
    r.clock.set(r.clock.now().add(const Duration(hours: 1)));
    await r.sync.syncNow();
    expect(r.engine.moveChecked, [oldServer]);
    expect(r.syncs, 3);
  });

  test('a failed check is no move and is asked again next time', () async {
    final r = await rig(DeviceMode.synced, moveCheckDue: true);
    r.engine.checkMovedResult = (_) =>
        throw const PrioException('sync_unreachable', 'down');
    await r.sync.syncNow();
    expect(r.settings.serverUrl, oldServer);
    expect(r.settings.lastMoveCheck, isNull);
    expect(r.sync.status, SyncStatus.idle);
    await r.sync.syncNow();
    expect(r.engine.moveChecked, [oldServer, oldServer]);
  });

  test(
    'an unreachable server answers no move; the failed sync clears the mark',
    () async {
      final r = await rig(DeviceMode.synced, moveCheckDue: true);
      // As the bridge does: unreachable is `null`, not an error.
      r.engine.checkMovedResult = (_) => null;
      r.engine.failSyncNext = const PrioException('sync_unreachable', 'down');
      await r.sync.syncNow();
      expect(r.settings.lastMoveCheck, isNull);
      await r.sync.syncNow();
      // Asked before and after the failed sync, then again before the next.
      expect(r.engine.moveChecked, hasLength(3));
    },
  );

  test('a sync error runs the check; a move found then syncs there', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failSyncNext = const PrioException('sync_rejected', 'gone');
    r.engine.checkMovedResult = (s) => s == oldServer ? newServer : null;
    await r.sync.syncNow();
    expect(r.engine.moveChecked, [oldServer]);
    expect(r.engine.syncServers, [oldServer, newServer]);
    expect(r.settings.serverUrl, newServer);
    expect(r.sync.status, SyncStatus.idle);
    expect(r.sync.takeMovedNotice(), 'new.example.com');
  });

  test("the check's own failure never replaces the sync error", () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failSyncNext = const PrioException('unknown_account', 'no');
    r.engine.checkMovedResult = (_) =>
        throw const PrioException('sync_unreachable', 'down');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.unknownAccount);
    r.engine.failSyncNext = const PrioException('history_mismatch', 'no');
    r.engine.checkMovedResult = (_) => null;
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.historyMismatch);
    expect(r.settings.serverUrl, oldServer);
  });

  test('the mismatch offer stays up while a later sync runs', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failSyncNext = const PrioException('history_mismatch', 'no');
    await r.sync.syncNow();
    expect(r.sync.mismatchOffer, isTrue);
    final gate = Completer<void>();
    r.engine.gate = gate;
    r.engine.failSyncNext = const PrioException('history_mismatch', 'no');
    final run = r.sync.syncNow();
    await Future<void>.delayed(Duration.zero);
    expect(r.sync.status, SyncStatus.syncing);
    expect(r.sync.mismatchOffer, isTrue);
    gate.complete();
    await run;
    expect(r.sync.mismatchOffer, isTrue);
    r.engine.gate = null;
    await r.sync.syncNow();
    expect(r.sync.mismatchOffer, isFalse, reason: 'a good sync ends it');
  });

  test(
    'resolveMismatch rejoins the stored key and server with the mode',
    () async {
      final r = await rig(DeviceMode.synced);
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
    final r = await rig(DeviceMode.synced);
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
    final r = await rig(DeviceMode.synced);
    r.engine.probeResult = (_) => ServerProbeDto.noData;
    expect(await r.sync.probe(newServer), ServerProbeDto.noData);
    expect(r.engine.probedServers, [newServer]);
  });

  test('uploadTo saves the server and a pending marker first', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.uploadTo(newServer);
    expect(r.engine.uploadServers, [newServer]);
    expect(r.engine.syncServers, isEmpty);
    expect(r.settings.serverUrl, newServer);
    expect(r.settings.pendingUpload, isFalse, reason: 'cleared on success');
    expect(r.sync.pendingUploadTo, isNull);
    expect(r.sync.status, SyncStatus.idle);
    expect(r.sync.lastSynced, r.clock.now());
  });

  // The core rebuilds the replica before it uploads, so an upload that fails
  // part way must never be followed by a plain sync to the old server.
  test('a failed upload is retried to the new server, never synced to the '
      'old one', () async {
    final r = await rig(DeviceMode.synced, moveCheckDue: true);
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
    expect(r.engine.syncServers, isNot(contains(oldServer)));
  });

  test('the background path retries a pending upload the same way', () async {
    final r = await rig(DeviceMode.synced, moveCheckDue: true);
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
    expect(r.engine.moveChecked, isEmpty);
    expect(r.settings.serverUrl, newServer);
    expect(r.settings.pendingUpload, isTrue);

    final out = await syncWithServer(
      r.engine,
      r.settings,
      'prio1:k',
      r.clock.now(),
    );
    expect(out, isNotNull);
    expect(r.engine.uploadServers, [newServer, newServer]);
    expect(r.engine.syncServers, isEmpty);
    expect(r.settings.pendingUpload, isFalse);
  });

  test('upload_pending names the server and offers a retry there', () async {
    final r = await rig(DeviceMode.synced);
    expect(
      SyncController.statusFor('upload_pending'),
      SyncStatus.uploadPending,
    );
    r.engine.pendingUploadResult = newServer;
    r.engine.failSyncNext = const PrioException(
      'upload_pending',
      "This device's upload to $newServer hasn't finished. Retry it, or use "
          "the server's tasks.",
    );
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.uploadPending);
    expect(r.sync.mismatchOffer, isTrue);
    expect(r.sync.unfinishedUploadTo, newServer);
    expect(
      uploadPendingText(r.sync.unfinishedUploadTo),
      "This device's upload to new.example.com hasn't finished. Retry it, or "
      "use the server's tasks.",
    );
    // Retrying is the upload to that server, never a sync to the old one.
    await r.sync.uploadTo(newServer);
    expect(r.engine.uploadServers, [newServer]);
    expect(r.engine.syncServers, [oldServer]);
    expect(r.sync.status, SyncStatus.idle);
    expect(r.sync.mismatchOffer, isFalse);
    expect(r.sync.unfinishedUploadTo, isNull);
  });

  test('setServer ends a pending upload', () async {
    final r = await rig(DeviceMode.synced);
    r.settings.pendingUpload = true;
    await r.sync.setServer(newServer);
    expect(r.settings.pendingUpload, isFalse);
    expect(r.engine.syncServers, [newServer]);
  });

  test('setServer saves and syncs there', () async {
    final r = await rig(DeviceMode.synced);
    await r.sync.setServer(newServer);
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
