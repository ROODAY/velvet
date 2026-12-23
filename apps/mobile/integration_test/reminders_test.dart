// On-device reminder checks. `tool/e2e.sh reminders` runs them one by one and
// does the host-side parts (the CLI, granting permissions). Every wait here
// is bounded; none drives the notification shade.
@Timeout(Duration(minutes: 5))
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:velvet/main.dart' as app;
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/reminders/notifier.dart';
import 'package:velvet/src/reminders/reminder_scheduler.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/clock.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/task/task_detail_screen.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:shared_preferences/shared_preferences.dart';
import 'package:timezone/timezone.dart' as tz;

import 'marker.dart';
import 'support.dart';
import 'test_log.dart';

class _Rig {
  _Rig(this.engine, this.settings, this.plugin, this.scheduler)
    : secrets = SecretStore();
  final RustEngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final FlutterLocalNotificationsPlugin plugin;
  final ReminderScheduler scheduler;

  /// Signs in to the CLI's account with the e2e setup code.
  Future<void> signIn() async {
    final code = e2eCode();
    expect(code, isNotNull, reason: 'run through tool/e2e.sh');
    await signInWithCodeTo(engine, settings, secrets, code!);
  }

  Future<void> sync() => syncStoredSession(engine, settings, secrets);
}

Future<_Rig> _boot() async {
  // The host (tool/e2e.sh) grants this once flutter has installed the app.
  for (var i = 0; i < 40 && !await Permission.notification.isGranted; i++) {
    await Future<void>.delayed(const Duration(seconds: 1));
  }
  await initRust();
  tzdata.initializeTimeZones();
  final support = await getApplicationSupportDirectory();
  final dir = Directory('${support.path}/velvet')..createSync(recursive: true);
  final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
  tz.setLocalLocation(tz.getLocation(zone));
  final engine = RustEngineApi();
  await engine.open(dir.path, zone);
  final settings = await AppSettings.load();
  final plugin = FlutterLocalNotificationsPlugin();
  final notifier = LocalNotifier(plugin);
  await notifier.init((_) {});
  final scheduler = ReminderScheduler(
    engine,
    settings,
    notifier,
    const Clock(),
  );
  return _Rig(engine, settings, plugin, scheduler);
}

Future<String> _addAt(RustEngineApi e, String title, DateTime at) async {
  final out = await e.exec(
    CommandDto.addTask(
      NewTaskDto(
        list: const ListKeyDto.myTasks(),
        title: title,
        details: '',
        starred: false,
        tags: const [],
        when: WhenDto.at(at.millisecondsSinceEpoch),
      ),
    ),
  );
  return (out as CommandOutputDto_Task).field0;
}

Future<List<String?>> _pendingTitles(_Rig r) async =>
    (await r.plugin.pendingNotificationRequests()).map((p) => p.title).toList();

Future<List<String?>> _activeTitles(_Rig r) async =>
    (await r.plugin.getActiveNotifications()).map((n) => n.title).toList();

/// Polls [check] every half second until it holds, for at most [within].
Future<bool> _eventually(
  Future<bool> Function() check, {
  Duration within = const Duration(seconds: 30),
}) async {
  final end = DateTime.now().add(within);
  while (DateTime.now().isBefore(end)) {
    if (await check()) return true;
    await Future<void>.delayed(const Duration(milliseconds: 500));
  }
  return check();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  if (skipHostDriven('reminders')) return;

  // Arms a reminder a few seconds out, waits (the app need not be in front:
  // the alarm posts it without Dart) and checks the notification in the shade
  // carries the title only. A replan after that must not post it again.
  loggedTestWidgets('timed_reminder_notifies_in_background', (tester) async {
    final r = await _boot();
    await _addAt(
      r.engine,
      'E2E timed',
      DateTime.now().add(const Duration(seconds: 8)),
    );
    await r.scheduler.replan();
    expect(await _pendingTitles(r), contains('E2E timed'));

    final posted = await _eventually(
      () async => (await _activeTitles(r)).contains('E2E timed'),
    );
    expect(posted, isTrue, reason: 'the alarm never posted it');
    final n = (await r.plugin.getActiveNotifications()).firstWhere(
      (n) => n.title == 'E2E timed',
    );
    expect(n.body, anyOf(isNull, isEmpty));
    expect(await _pendingTitles(r), isNot(contains('E2E timed')));

    // The OS posted it, not Dart. A replan within the late window keeps it
    // as it is: one notification, no "Late:" copy.
    await r.scheduler.replan();
    final titles = await _activeTitles(r);
    expect(titles.where((t) => t == 'E2E timed'), hasLength(1));
    expect(
      titles.any((t) => t?.startsWith('Late: E2E timed') ?? false),
      isFalse,
    );
  });

  // A daily repeat nobody completed for three days: today's and the coming
  // days' reminders are armed, and yesterday's notification can't complete
  // today's occurrence.
  loggedTestWidgets('missed_repeat_reminds', (tester) async {
    final r = await _boot();
    final now = DateTime.now();
    int at(int days) => DateTime(
      now.year,
      now.month,
      now.day + days,
      23,
      59,
    ).millisecondsSinceEpoch;
    final out = await r.engine.exec(
      CommandDto.addTask(
        NewTaskDto(
          list: const ListKeyDto.myTasks(),
          title: 'E2E missed',
          details: '',
          starred: false,
          tags: const [],
          when: WhenDto.at(at(-3)),
          repeat: const RepeatRuleDto(
            freq: FreqDto.daily,
            interval: 1,
            weekdays: [],
            end: RepeatEndDto.never(),
          ),
        ),
      ),
    );
    final id = (out as CommandOutputDto_Task).field0;
    expect(r.engine.task(id)!.when, WhenDto.at(at(0)));
    await r.scheduler.replan();
    final armed = (await r.plugin.pendingNotificationRequests())
        .map((p) => p.payload)
        .toList();
    for (final day in [0, 1, 2]) {
      expect(armed, contains(reminderPayload(id, at(day))));
    }

    await r.engine.exec(completeCommand(reminderPayload(id, at(-1))));
    expect(r.engine.task(id)!.completed, isFalse);
    final done = await r.engine.exec(
      completeCommand(reminderPayload(id, at(0))),
    );
    expect(r.engine.task(id)!.completed, isTrue);
    final next = (done as CommandOutputDto_Successor).field0!;
    expect(r.engine.task(next)!.when, WhenDto.at(at(1)));
  });

  // The app's real response handler, called with what a tap delivers, opens
  // the task's detail screen.
  loggedTestWidgets('tap_opens_task', (tester) async {
    final r = await _boot();
    final id = await _addAt(
      r.engine,
      'E2E tap',
      DateTime.now().add(const Duration(hours: 2)),
    );
    r.settings.mode = DeviceMode.local;
    // Starts the whole app, as the launcher would.
    unawaited(app.main());
    var up = false;
    for (var i = 0; i < 60 && !up; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      up =
          app.debugNotificationResponder != null &&
          find.byType(MaterialApp).evaluate().isNotEmpty;
    }
    expect(up, isTrue, reason: 'the app did not start');
    await tester.pump(const Duration(seconds: 1));

    app.debugNotificationResponder!.handle(
      NotificationResponse(
        notificationResponseType: NotificationResponseType.selectedNotification,
        payload: id,
      ),
    );
    var open = false;
    for (var i = 0; i < 40 && !open; i++) {
      await tester.pump(const Duration(milliseconds: 250));
      open = find.byType(TaskDetailScreen).evaluate().isNotEmpty;
    }
    expect(open, isTrue, reason: 'the detail screen did not open');
    expect(find.text('E2E tap'), findsWidgets);
  });

  // The CLI added "E2E late" timed ten minutes ago and synced; the phone
  // syncs and the reminder fires at once, marked late.
  loggedTestWidgets('late_after_sync', (tester) async {
    final r = await _boot();
    await r.signIn();
    await r.sync();
    await r.scheduler.replan();
    expect(await _activeTitles(r), contains('Late: E2E late'));
  });

  // "E2E elsewhere" (30 min out) is armed and "E2E elsewhere shown" (one
  // minute ago) is in the shade. The host (watching for the marker) then
  // completes both with the CLI and syncs; after the next phone sync neither
  // may remain, neither pending nor posted.
  loggedTestWidgets('complete_elsewhere_cancels', (tester) async {
    // A clean slate: an earlier run on this device may already have posted
    // and recorded "E2E elsewhere shown" (it is due by then, and the app is
    // not always uninstalled between runs), and a recorded reminder is never
    // posted again.
    final prefs = await SharedPreferences.getInstance();
    await prefs.remove('shownReminders');
    await prefs.remove('armedReminders');
    final r = await _boot();
    await r.plugin.cancelAll();
    await r.signIn();
    await r.sync();
    await r.scheduler.replan();
    expect(await _pendingTitles(r), contains('E2E elsewhere'));
    // Posted as "Late: …" once it is five minutes overdue (a slow runner).
    bool shownPosted(List<String?> t) =>
        t.contains('E2E elsewhere shown') ||
        t.contains(lateTitle('E2E elsewhere shown'));
    final active = await _activeTitles(r);
    expect(
      shownPosted(active),
      isTrue,
      reason:
          'active: $active, '
          'notifications granted: ${await Permission.notification.isGranted}, '
          'pending: ${await _pendingTitles(r)}',
    );
    await marker('ARMED');
    var gone = false;
    for (var i = 0; i < 40 && !gone; i++) {
      await Future<void>.delayed(const Duration(seconds: 2));
      await r.sync();
      await r.scheduler.replan();
      gone =
          !(await _pendingTitles(r)).contains('E2E elsewhere') &&
          !shownPosted(await _activeTitles(r));
    }
    expect(gone, isTrue, reason: 'still pending or posted');
  });
}
