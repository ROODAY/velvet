// Cross-device checks against the host sync server, with the CLI as the
// second device. Each test is one scenario of `tool/e2e.sh` (the script does
// the CLI, adb and server parts and waits for the `E2E-...` markers printed
// here); a test file runs one test per `flutter test` run because the engine
// is one per process. Every wait is bounded, and so is each test (_syncTest).
// The phone signs in through the app's sign-in machine: with the setup code
// the script made (`PRIO_CODE`), or with `PRIO_EMAIL`/`PRIO_PASSWORD`.

import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:prio/main.dart' as app;
import 'package:prio/src/account/signin.dart';
import 'package:prio/src/core/engine.dart';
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

/// A test of this file, limited to 3 minutes ([minutes]). On a device a test
/// has no limit by default (see test_log.dart), so a hang would use up the
/// whole CI group; this fails it with the test's name instead.
/// `persists_across_force_stop: add` waits 120 s on purpose.
void _syncTest(
  String description,
  WidgetTesterCallback body, {
  int minutes = 3,
}) => loggedTestWidgets(
  description,
  body,
  timeout: Timeout(Duration(minutes: minutes)),
);

String _code() {
  final code = e2eCode();
  expect(code, isNotNull, reason: 'run through tool/e2e.sh');
  return code!;
}

({String email, String password}) _account() {
  final a = e2eAccount();
  expect(a, isNotNull, reason: 'run through tool/e2e.sh');
  return a!;
}

/// Writes a setup code for the host into `e2e-code` (it reads it with
/// `run-as`), then the marker [name].
Future<void> _codeForHost(Rig r, String name) async {
  final pc = await r.accounts.pairCode();
  final dir = await getApplicationSupportDirectory();
  await File('${dir.path}/e2e-code').writeAsString(pc.code, flush: true);
  await marker(name);
}

/// A sign-in step of the kind [T] among the rig's last sign-in's.
bool _saw<T extends SignInStep>(Rig r) => r.steps.whereType<T>().isNotEmpty;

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
  // "CLI two" (not in `create`, where the phone signs up a new account). The
  // phone has "Phone local" before it signs in.

  _syncTest('create_join_local_modes: create', (tester) async {
    final r = await bootRig();
    await r.add('Phone local');
    final a = _account();
    await r.signUp(a.email, a.password);
    // A new key, and nothing on the server, so no question.
    expect(_saw<WordsStep>(r), isTrue);
    expect(_saw<QuestionStep>(r), isFalse);
    expect(r.settings.mode, DeviceMode.synced);
    expect(r.settings.account?.email, a.email);
    expect(r.all(), ['Phone local']);
    expect((await r.syncSession()).changed, isFalse);
    // The host joins with this device's setup code and finds the task.
    await _codeForHost(r, 'CODE-READY');
    expect(
      await hostSignal('JOINED'),
      isNotNull,
      reason: 'the host never joined with the setup code',
    );
  });

  Future<void> joinWith(JoinModeDto mode, List<String> want) async {
    final r = await bootRig();
    await r.add('Phone local');
    await r.signInWithCode(_code(), choice: SignInChoice.join(mode));
    expect(_saw<QuestionStep>(r), isTrue, reason: 'no question: ${r.steps}');
    expect(r.all(), unorderedEquals(want));
  }

  _syncTest(
    'create_join_local_modes: merge',
    (tester) => joinWith(JoinModeDto.merge, [
      'CLI one',
      'CLI two',
      'Phone local',
    ]),
  );

  _syncTest(
    'create_join_local_modes: keep_local',
    (tester) => joinWith(JoinModeDto.keepLocal, ['Phone local']),
  );

  _syncTest(
    'create_join_local_modes: keep_remote',
    (tester) => joinWith(JoinModeDto.keepRemote, ['CLI one', 'CLI two']),
  );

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
    final r = await bootRig();
    await r.signInWithCode(_code());
    expect(_saw<QuestionStep>(r), isFalse);
    expect(r.open(), ['CLI A']);

    await r.add('Phone B');
    await r.syncSession();
    await marker('PHONE-PUSHED');

    // The host's CLI syncs, adds "CLI C", completes "CLI A" and syncs.
    final got = await eventually(() async {
      await r.syncSession();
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
    final r = await bootRig();
    await r.signInWithCode(_code());
    expect(r.open(), ['Repeater']);
    await r.engine.exec(CommandDto.complete(id: r.idOfOpen('Repeater')));
    await r.syncSession();
    // The completed task's successor (yesterday) is the one open task.
    expect(r.open(), ['Repeater']);
    expect(r.completed(), ['Repeater']);
    await marker('PHONE-COMPLETED');
    // Give the host time to sync the CLI, then see its side merged too.
    final merged = await eventually(() async {
      await r.syncSession();
      return r.open().length == 1 && r.completed().length == 1;
    }, within: const Duration(seconds: 20));
    expect(merged, isTrue);
  });

  // ---- server_upload_and_switch: the CLI's "CLI base" is on the server;
  // a second, empty server is at SERVER2. The phone signs in with the code,
  // adds "Phone A", signs out (its tasks stay), signs up on the second server
  // with a new account (PRIO_EMAIL) and uploads its tasks there ("CLI base"
  // and "Phone A"). It hands the host a setup code; the host's CLI joins with
  // it, gets both and adds "CLI on new", which reaches the phone there.
  _syncTest('server_upload_and_switch', (tester) async {
    const server2 = String.fromEnvironment('SERVER2');
    expect(server2, isNotEmpty, reason: 'run through tool/e2e.sh');
    final r = await bootRig();
    await r.signInWithCode(_code());
    expect(r.open(), ['CLI base']);
    await r.add('Phone A');
    // A sync asks the server whether it moved (it didn't).
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.settings.lastMoveCheck, isNotNull);
    expect(r.settings.serverUrl, r.server);

    await r.accounts.signOut(removeData: false);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.signedOut);
    expect(r.open(), unorderedEquals(['CLI base', 'Phone A']));

    final a = _account();
    await r.signUp(a.email, a.password, on: server2);
    expect(r.settings.serverUrl, server2);
    expect(r.settings.account?.email, a.email);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    await _codeForHost(r, 'PHONE-UPLOADED');

    final got = await eventually(() async {
      await r.sync.syncNow();
      return r.open().contains('CLI on new');
    });
    expect(got, isTrue, reason: "the CLI's task on the new server");
    expect(r.sync.status, SyncStatus.idle);
    expect(r.open(), containsAll(['CLI base', 'Phone A', 'CLI on new']));
  });

  // ---- persists_across_force_stop: the app's data outlives a kill of the
  // process (`adb shell am force-stop app.prio`).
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
    final r = await bootRig();
    await r.signInWithCode(_code());
    expect(r.open(), ['Offline base']);
    await r.syncSession();
    await _startApp(tester);
    final scope = _scope(tester);
    await marker('ONLINE');

    // Wait for the host to stop the server: a sync now fails as unreachable.
    var down = false;
    for (var i = 0; i < 120 && !down; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      try {
        await r.syncSession();
      } on PrioException catch (e) {
        down = e.kind == 'sync_unreachable';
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

  // ---- signin_codes_and_signout: the phone signs in with the code and adds
  // "Phone signed"; the host's CLI sees it, then revokes the phone's session.
  // The next sync reads signed out (the task stays); a password sign-in
  // needs no key (this device has it). A second sign-up is left at its words
  // step: the host kills the app there, and the next run (`after kill`) finds
  // the first account, not a new one.
  _syncTest('signin_codes_and_signout: sign in', (tester) async {
    final r = await bootRig();
    await r.signInWithCode(_code());
    await r.add('Phone signed');
    await r.syncSession();
    await marker('PHONE-ADDED');

    expect(
      await hostSignal('REVOKED'),
      isNotNull,
      reason: "the host never revoked the phone's session",
    );
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.signedOut);
    expect(await r.secrets.session.read(), isNull);
    expect(r.all(), contains('Phone signed'));

    final a = _account();
    await r.logIn(a.email, a.password);
    expect(r.steps, [const DoneStep(0)], reason: 'a key step: ${r.steps}');
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);

    final other = 't-${DateTime.now().microsecondsSinceEpoch}@example.test';
    final step = await r.accounts.signInOp(
      () => r.signIn.signup(r.server, other, a.password, null),
    );
    expect(step, isA<WordsStep>());
    await marker('AT-WORDS');
    // The host kills this process (the test runner first, then the app).
    await Future<void>.delayed(const Duration(seconds: 120));
  }, minutes: 5);

  _syncTest('signin_codes_and_signout: after kill', (tester) async {
    final r = await bootRig();
    expect(r.settings.account?.email, _account().email);
    expect(await r.secrets.session.read(), isNotNull);
    expect(r.all(), contains('Phone signed'));
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
  });

  // ---- rotation_with_cli: the phone signs in with the code and syncs, then
  // stops syncing (offline) and adds "Phone offline edit". The host's CLI
  // replaces the key, which signs the phone out, and hands it a new code
  // (`e2e-host-CODE`). The phone comes back: signed out; the new code signs
  // it in again with a rejoin that adds its offline edit.
  _syncTest('rotation_with_cli', (tester) async {
    final r = await bootRig();
    await r.signInWithCode(_code());
    await r.syncSession();
    // Offline from here: the rig's controller syncs only when asked, and a
    // sync the sign-in asked for is done first.
    final release = r.sync.hold();
    await Future<void>.delayed(const Duration(seconds: 2));
    await r.add('Phone offline edit');
    await marker('EDITED');

    final code = await hostSignal(
      'CODE',
      within: const Duration(minutes: 3),
    );
    expect(code, isNotNull, reason: 'the host never sent a new code');
    release();
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.signedOut);

    final done = await r.signInWithCode(code!);
    expect(done.applied, 1, reason: 'steps: ${r.steps}');
    await r.syncSession();
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
    expect(r.all(), contains('Phone offline edit'));
    await marker('REJOINED');
  }, minutes: 6);

  // ---- migration_from_0_3: a 0.3.x device. The host made a `prio1:` key
  // (PRIO_LEGACY_KEY, of PRIO_LEGACY_CLIENT), the operator made it an
  // account (PRIO_EMAIL) and the host's CLI synced "From 0.3" on the plain
  // route. The phone holds what 0.3.x stored, and "Made offline"; a password
  // sign-in needs no key, keeps both tasks and drops the legacy key.
  _syncTest('migration_from_0_3', (tester) async {
    const legacy = String.fromEnvironment('PRIO_LEGACY_KEY');
    const clientId = String.fromEnvironment('PRIO_LEGACY_CLIENT');
    expect(legacy, isNotEmpty, reason: 'run through tool/e2e.sh');
    expect(clientId, isNotEmpty, reason: 'run through tool/e2e.sh');
    final r = await bootRig();
    await r.secrets.legacyKey.write(legacy);
    r.settings.serverUrl = r.server;
    r.settings.lastClientId = clientId;
    r.settings.mode = DeviceMode.synced;
    await r.add('Made offline');

    final a = _account();
    await r.logIn(a.email, a.password);
    expect(r.steps, [const DoneStep(0)], reason: 'a key step: ${r.steps}');
    expect(r.all(), unorderedEquals(['From 0.3', 'Made offline']));
    expect(await r.secrets.legacyKey.read(), isNull);
    expect(r.settings.account?.clientId, clientId);
    expect(r.settings.account?.keyFormat, 1);
    await r.sync.syncNow();
    expect(r.sync.status, SyncStatus.idle);
  });
}
