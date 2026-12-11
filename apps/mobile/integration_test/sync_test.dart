// Cross-device checks against the host sync server, with the CLI as the
// second device. Each test is one scenario of `tool/e2e.sh` (the script does
// the CLI, adb and server parts and waits for the `E2E-...` markers printed
// here); a test file runs one test per `flutter test` run because the engine
// is one per process. Every wait is bounded, and so is each test (_syncTest).

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:prio/main.dart' as app;
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/ui/scope.dart';
import 'package:timezone/timezone.dart' as tz;

import 'rig.dart';
import 'support.dart';
import 'test_log.dart';

/// The zone the script switches the device to (`tz_change_replans`).
const _tzTarget = String.fromEnvironment(
  'TZ_TARGET',
  defaultValue: 'Asia/Tokyo',
);

/// A test of this file, limited to 3 minutes. On a device a test has no limit
/// by default (see test_log.dart), so a hang would use up the whole CI group;
/// this fails it with the test's name instead. The longest,
/// `persists_across_force_stop: add`, waits 120 s on purpose.
void _syncTest(String description, WidgetTesterCallback body) =>
    loggedTestWidgets(
      description,
      body,
      timeout: const Timeout(Duration(minutes: 3)),
    );

String _key() {
  final key = e2eKey();
  expect(key, isNotNull, reason: 'run through tool/e2e.sh');
  return key!;
}

/// Starts the whole app as the launcher would and waits for Home.
Future<void> _startApp(WidgetTester tester) async {
  unawaited(app.main());
  var up = false;
  for (var i = 0; i < 120 && !up; i++) {
    await tester.pump(const Duration(milliseconds: 500));
    up = find.byTooltip('Create new task').evaluate().isNotEmpty;
  }
  expect(up, isTrue, reason: 'the app did not reach Home');
}

PrioScope _scope(WidgetTester tester) =>
    PrioScope.of(tester.element(find.byType(Scaffold).first));

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  if (skipHostDriven('sync')) return;

  // ---- create_join_local_modes: the CLI's account holds "CLI one" and
  // "CLI two" (not in `create`, where the account is new and empty). The
  // phone has "Phone local" before it joins.

  _syncTest('create_join_local_modes: create', (tester) async {
    final r = await bootRig();
    await r.add('Phone local');
    final check = await r.join(_key());
    // Nothing on the server, so no question.
    expect(check.ask, isFalse);
    expect(check.remoteTasks, 0);
    expect(r.settings.mode, DeviceMode.synced);
    expect(r.all(), ['Phone local']);
    expect(
      await r.engine.sync(r.server, _key()).then((o) => o.changed),
      isFalse,
    );
  });

  _syncTest('create_join_local_modes: merge', (tester) async {
    final r = await bootRig();
    await r.add('Phone local');
    final check = await r.join(_key(), mode: JoinModeDto.merge);
    expect(check.ask, isTrue);
    expect(check.remoteTasks, 2);
    expect(check.localTasks, 1);
    expect(r.all(), unorderedEquals(['CLI one', 'CLI two', 'Phone local']));
  });

  _syncTest('create_join_local_modes: keep_local', (tester) async {
    final r = await bootRig();
    await r.add('Phone local');
    final check = await r.join(_key(), mode: JoinModeDto.keepLocal);
    expect(check.ask, isTrue);
    expect(r.all(), ['Phone local']);
  });

  _syncTest('create_join_local_modes: keep_remote', (tester) async {
    final r = await bootRig();
    await r.add('Phone local');
    final check = await r.join(_key(), mode: JoinModeDto.keepRemote);
    expect(check.ask, isTrue);
    expect(r.all(), unorderedEquals(['CLI one', 'CLI two']));
  });

  // Local mode makes no request: the server's tasks never arrive and the
  // phone's never leave.
  _syncTest('create_join_local_modes: local', (tester) async {
    final r = await bootRig();
    r.settings.mode = DeviceMode.local;
    await r.add('Phone only');
    await r.sync.syncNow();
    r.sync.onLocalEdit();
    await Future<void>.delayed(const Duration(seconds: 1));
    expect(r.sync.status, SyncStatus.local);
    expect(r.sync.lastSynced, isNull);
    expect(r.all(), ['Phone only']);
  });

  // ---- both_directions_with_cli: the CLI's "CLI A" is on the server.
  _syncTest('both_directions_with_cli', (tester) async {
    final key = _key();
    final r = await bootRig();
    final check = await r.join(key);
    expect(check.ask, isFalse);
    expect(r.open(), ['CLI A']);

    await r.add('Phone B');
    await r.engine.sync(r.server, key);
    await marker('PHONE-PUSHED');

    // The host's CLI syncs, adds "CLI C", completes "CLI A" and syncs.
    final got = await eventually(() async {
      await r.engine.sync(r.server, key);
      return r.open().contains('CLI C') && r.completed().contains('CLI A');
    });
    expect(
      got,
      isTrue,
      reason:
          'the CLI changes did not arrive: open ${r.open()}, '
          'completed ${r.completed()}',
    );
    expect(r.open(), unorderedEquals(['Phone B', 'CLI C']));
  });

  // ---- completed_repeating_one_successor: the CLI added "Repeater" (daily,
  // two days ago), synced, then completed it offline. The phone, which has
  // the open task from the server, completes it too and syncs; the host then
  // syncs the CLI and counts the open "Repeater" tasks.
  _syncTest('completed_repeating_one_successor', (tester) async {
    final key = _key();
    final r = await bootRig();
    await r.join(key);
    expect(r.open(), ['Repeater']);
    await r.engine.exec(CommandDto.complete(id: r.idOfOpen('Repeater')));
    await r.engine.sync(r.server, key);
    // The completed task's successor (yesterday) is the one open task.
    expect(r.open(), ['Repeater']);
    expect(r.completed(), ['Repeater']);
    await marker('PHONE-COMPLETED');
    // Give the host time to sync the CLI, then see its side merged too.
    final merged = await eventually(() async {
      await r.engine.sync(r.server, key);
      return r.open().length == 1 && r.completed().length == 1;
    }, within: const Duration(seconds: 20));
    expect(merged, isTrue);
  });

  // ---- persists_across_force_stop: the app's data outlives a kill of the
  // process (`adb shell am force-stop app.prio`).
  // ---- server_upload_and_switch: the CLI's "CLI base" is on the server;
  // a second, empty server is at SERVER2. The phone checks the addresses,
  // uploads its tasks there ("CLI base" and "Phone A"); the host's CLI, as a
  // fresh replica with the same key, points at it, gets both and adds
  // "CLI on new", which reaches the phone there.
  _syncTest('server_upload_and_switch', (tester) async {
    const server2 = String.fromEnvironment('SERVER2');
    expect(server2, isNotEmpty, reason: 'run through tool/e2e.sh');
    final r = await bootRig();
    await r.join(_key());
    expect(r.open(), ['CLI base']);
    await r.add('Phone A');
    // The first sync asks the server whether it moved (it didn't).
    expect(r.settings.lastMoveCheck, isNull);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.settings.lastMoveCheck, isNotNull);
    expect(r.settings.serverUrl, r.server);

    expect(await r.sync.probe(r.server), ServerProbeDto.hasData);
    expect(await r.sync.probe(server2), ServerProbeDto.noData);
    expect(await r.sync.probe('http://10.0.2.2:9'), ServerProbeDto.unreachable);
    await r.sync.uploadTo(server2);
    expect(r.settings.serverUrl, server2);
    expect(await r.sync.probe(server2), ServerProbeDto.hasData);
    await marker('PHONE-UPLOADED');

    final got = await eventually(() async {
      await r.sync.syncNow();
      return r.open().contains('CLI on new');
    });
    expect(got, isTrue, reason: "the CLI's task on the new server");
    expect(r.sync.status, SyncStatus.idle);
    expect(r.open(), containsAll(['CLI base', 'Phone A', 'CLI on new']));
  });

  _syncTest('persists_across_force_stop: add', (tester) async {
    final r = await bootRig();
    r.settings.mode = DeviceMode.local;
    await r.add('Persist me');
    final id = r.idOfOpen('Persist me');
    await r.engine.exec(
      CommandDto.updateTask(
        id: id,
        patch: const TaskPatchDto(
          when: PatchWhen.keep(),
          deadline: PatchDate.keep(),
          repeat: PatchRepeat.keep(),
          starred: true,
        ),
      ),
    );
    // Let the settings write reach the platform before the process dies.
    await Future<void>.delayed(const Duration(seconds: 1));
    await marker('PERSIST-ADDED');
    // The host kills this process (the test runner first, then the app).
    await Future<void>.delayed(const Duration(seconds: 120));
  });

  _syncTest('persists_across_force_stop: check', (tester) async {
    final r = await bootRig();
    expect(r.open(), contains('Persist me'));
    expect(
      r
          .view()
          .open
          .firstWhere((n) => n.task.title == 'Persist me')
          .task
          .starred,
      isTrue,
    );
    expect(r.settings.mode, DeviceMode.local);
  });

  // ---- offline_then_online_syncs_pending_edits: one run. The phone joins
  // the CLI's account (which holds "Offline base") while the server is up and
  // prints a marker. The host then stops its server. The phone edits with the
  // real UI (no error shows), prints another marker, and the host brings the
  // server back; the app syncs the pending edit by itself.
  _syncTest('offline_then_online_syncs_pending_edits: offline', (tester) async {
    final key = _key();
    final r = await bootRig();
    await r.join(key);
    expect(r.open(), ['Offline base']);
    await r.engine.sync(r.server, key);
    await _startApp(tester);
    final scope = _scope(tester);
    await marker('ONLINE');

    // Wait for the host to stop the server: a sync now fails as unreachable.
    var down = false;
    for (var i = 0; i < 120 && !down; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      try {
        await r.engine.sync(r.server, key);
      } on Object {
        down = true;
      }
    }
    expect(down, isTrue, reason: 'the server never went away');

    // An edit through the add sheet, then the sync it triggers fails quietly.
    await tester.tap(find.byTooltip('Create new task'));
    await tester.pump(const Duration(seconds: 1));
    await tester.enterText(
      find.widgetWithText(TextField, 'New task'),
      'Offline edit',
    );
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.widgetWithText(TextButton, 'Save'));
    for (var i = 0; i < 16; i++) {
      await tester.pump(const Duration(milliseconds: 500));
    }
    var quiet = false;
    for (var i = 0; i < 120 && !quiet; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      await scope.sync.syncNow(reason: 'test');
      quiet = scope.sync.status == SyncStatus.offline;
    }
    expect(scope.sync.status, SyncStatus.offline);
    expect(find.byIcon(Icons.error_outline), findsNothing);
    expect(find.textContaining("Couldn't"), findsNothing);
    expect(find.textContaining('rejected'), findsNothing);
    expect(find.text('Offline edit'), findsWidgets);
    await marker('EDITED-OFFLINE');

    // The host starts the server again; the app's own sync (interval,
    // resume or a manual one) delivers the edit with nothing lost.
    final back = await eventually(() async {
      await tester.pump(const Duration(milliseconds: 250));
      await scope.sync.syncNow(reason: 'test');
      return scope.sync.status == SyncStatus.idle;
    }, within: const Duration(seconds: 120));
    expect(back, isTrue, reason: 'never synced after the server returned');
    expect(scope.sync.lastSynced, isNotNull);
    expect(r.open(), contains('Offline edit'));
    await marker('SYNCED-ONLINE');
  });

  // ---- tz_change_replans: with the app running, the host moves the device
  // to _tzTarget. The view's today and the armed reminder follow.
  _syncTest('tz_change_replans', (tester) async {
    final r = await bootRig();
    r.settings.mode = DeviceMode.local;
    final before = tz.local;
    expect(before.name, isNot(_tzTarget), reason: 'device already there');
    final target = tz.getLocation(_tzTarget);

    // An all-day task three days on; its reminder is at the all-day time
    // (09:00) in the device's zone, so a new zone moves the instant.
    final day = DateTime.now().toUtc().add(const Duration(days: 3));
    final ymd = day.toIso8601String().substring(0, 10);
    final id = await r.add('TZ task', when: WhenDto.allDay(ymd));
    await _startApp(tester);
    final scope = _scope(tester);

    int fireIn(tz.Location zone) => tz.TZDateTime(
      zone,
      day.year,
      day.month,
      day.day,
      (r.settings.reminderMinutes ?? defaultReminderMinutes) ~/ 60,
      (r.settings.reminderMinutes ?? defaultReminderMinutes) % 60,
    ).millisecondsSinceEpoch;
    int? armed() {
      for (final e in r.settings.armedReminders.entries) {
        if (e.key.contains(id)) return e.value;
      }
      return null;
    }

    await r.settings.reload();
    final armedBefore = await eventually(() async {
      await tester.pump(const Duration(milliseconds: 250));
      await r.settings.reload();
      return armed() == fireIn(before);
    }, within: const Duration(seconds: 30));
    expect(
      armedBefore,
      isTrue,
      reason: 'not armed for ${before.name}: ${armed()}',
    );
    await marker('TZ-READY');

    // The host switches the zone and brings the app back to the front.
    final moved = await eventually(() async {
      await tester.pump(const Duration(milliseconds: 250));
      await r.settings.reload();
      return tz.local.name == _tzTarget && armed() == fireIn(target);
    }, within: const Duration(seconds: 60));
    expect(tz.local.name, _tzTarget);
    final expectedToday = DateTime.now().toUtc().add(
      tz.TZDateTime.now(target).timeZoneOffset,
    );
    expect(
      scope.views.today,
      expectedToday.toIso8601String().substring(0, 10),
      reason: 'the view still shows the old zone\'s today',
    );
    expect(moved, isTrue, reason: 'armed ${armed()} want ${fireIn(target)}');
  });
}
