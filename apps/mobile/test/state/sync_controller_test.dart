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

  Future<void> init({required DeviceMode mode, String? key = 'prio1:k'}) async {
    SharedPreferences.setMockInitialValues({'mode': mode.name});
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

Future<Rig> rig(DeviceMode mode, {String? key = 'prio1:k'}) async {
  final r = Rig();
  await r.init(mode: mode, key: key);
  return r;
}

void main() {
  hangGuardTests();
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
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.rejected);
    for (final kind in ['unknown_account', 'history_mismatch']) {
      r.engine.failNext = PrioException(kind, 'no');
      await r.sync.syncNow();
      expect(r.sync.status, SyncStatus.rejected, reason: kind);
    }
    r.engine.failNext = const PrioException('corrupt', 'bad');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.error);
  });

  test('non_prio_error_sets_error_and_does_not_throw', () async {
    final r = await rig(DeviceMode.synced);
    r.engine.failNextRaw = Exception('platform said prio1:secret');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.error);

    final r2 = Rig();
    SharedPreferences.setMockInitialValues({'mode': 'synced'});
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
    SharedPreferences.setMockInitialValues({'mode': 'synced'});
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
