// On-device reminder checks. `tool/e2e.sh reminders` runs them in order and
// does the host-side parts (the CLI, the shade, adb).
import 'dart:io';

import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/reminders/notifier.dart';
import 'package:prio/src/reminders/reminder_scheduler.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/clock.dart';
import 'package:prio/src/state/settings.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import 'support.dart';

class _Rig {
  _Rig(this.engine, this.settings, this.plugin, this.scheduler);
  final RustEngineApi engine;
  final AppSettings settings;
  final FlutterLocalNotificationsPlugin plugin;
  final ReminderScheduler scheduler;
}

Future<_Rig> _boot() async {
  // The host (tool/e2e.sh) grants this once flutter has installed the app.
  for (var i = 0; i < 40 && !await Permission.notification.isGranted; i++) {
    await Future<void>.delayed(const Duration(seconds: 1));
  }
  await initRust();
  tzdata.initializeTimeZones();
  final support = await getApplicationSupportDirectory();
  final dir = Directory('${support.path}/prio')..createSync(recursive: true);
  final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
  tz.setLocalLocation(tz.getLocation(zone));
  final engine = RustEngineApi();
  await engine.open(dir.path, zone);
  final settings = await AppSettings.load();
  final plugin = FlutterLocalNotificationsPlugin();
  final notifier = LocalNotifier(plugin);
  await notifier.init((_) {});
  final scheduler = ReminderScheduler(engine, settings, notifier, const Clock());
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

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  // Arms a reminder 70 s out. The host then sends the app to the background
  // and looks for it in the shade (the alarm fires without the app running).
  testWidgets('timed_reminder_notifies_in_background', (tester) async {
    final r = await _boot();
    await _addAt(
      r.engine,
      'E2E timed',
      DateTime.now().add(const Duration(seconds: 70)),
    );
    await r.scheduler.replan();
    expect(await _pendingTitles(r), contains('E2E timed'));
  });

  // The CLI added "E2E late" timed ten minutes ago and synced; the phone
  // syncs and the reminder fires at once, marked late.
  testWidgets('late_after_sync', (tester) async {
    final r = await _boot();
    final key = e2eKey();
    expect(key, isNotNull, reason: 'run through tool/e2e.sh');
    await r.engine.sync(key!);
    await r.scheduler.replan();
    expect(await _activeTitles(r), contains('Late: E2E late'));
  });

  // "E2E elsewhere" (30 min out) comes from the server and is armed. The
  // host (watching for the marker) then completes it with the CLI and syncs;
  // after the next phone sync it must not be armed any more.
  testWidgets('complete_elsewhere_cancels', (tester) async {
    final key = e2eKey()!;
    final r = await _boot();
    await r.engine.sync(key);
    await r.scheduler.replan();
    expect(await _pendingTitles(r), contains('E2E elsewhere'));
    // ignore: avoid_print
    print('E2E-ARMED');
    var armed = true;
    for (var i = 0; i < 40 && armed; i++) {
      await Future<void>.delayed(const Duration(seconds: 2));
      await r.engine.sync(key);
      await r.scheduler.replan();
      armed = (await _pendingTitles(r)).contains('E2E elsewhere');
    }
    expect(armed, isFalse);
  });
}
