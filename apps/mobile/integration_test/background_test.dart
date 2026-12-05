// On-device checks of the background sync and the notification action.
// `tool/e2e.sh worker_syncs | worker_foreground | action_complete |
// worker_unreachable` run them one by one with the host-side parts (the CLI,
// permissions). Every wait is bounded.
import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:prio/main.dart' as app;
import 'package:prio/src/background/background.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/reminders/notifier.dart';
import 'package:prio/src/rust/api/engine.dart' as rust;
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/key_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:workmanager/workmanager.dart';

import 'support.dart';

/// Brings the engine up as the app does and puts the device in synced mode
/// with the e2e key.
Future<(RustEngineApi, FlutterLocalNotificationsPlugin)> _boot() async {
  // The host (tool/e2e.sh) grants this once flutter has installed the app.
  for (var i = 0; i < 40 && !await Permission.notification.isGranted; i++) {
    await Future<void>.delayed(const Duration(seconds: 1));
  }
  // The same factory the background isolates use.
  final c = await BackgroundContext.open();
  final key = e2eKey();
  expect(key, isNotNull, reason: 'run through tool/e2e.sh');
  await KeyStore().write(key!);
  c.settings.mode = DeviceMode.synced;
  // Writes behind: let them reach the platform before another isolate reads.
  await Future<void>.delayed(const Duration(seconds: 1));
  final plugin = FlutterLocalNotificationsPlugin();
  return (c.engine, plugin);
}

List<String> _titles(RustEngineApi e) {
  final today = DateTime.now().toIso8601String().substring(0, 10);
  final v = e.listView(const ListKeyDto.myTasks(), today);
  return [
    for (final n in v.open) n.task.title,
    for (final t in v.completed) t.title,
  ];
}

Future<List<String?>> _active(FlutterLocalNotificationsPlugin p) async =>
    (await p.getActiveNotifications()).map((n) => n.title).toList();

Future<bool> _eventually(
  Future<bool> Function() check, {
  Duration within = const Duration(seconds: 90),
}) async {
  final end = DateTime.now().add(within);
  while (DateTime.now().isBefore(end)) {
    if (await check()) return true;
    await Future<void>.delayed(const Duration(milliseconds: 500));
  }
  return check();
}

Future<void> _addTask(RustEngineApi e, String title) => e.exec(
  CommandDto.addTask(
    NewTaskDto(
      list: const ListKeyDto.myTasks(),
      title: title,
      details: '',
      starred: false,
    ),
  ),
);

/// The worker records its start; it must be later than [since].
Future<void> _expectWorkerRan(int since) async {
  final s = await AppSettings.load();
  final ran = await _eventually(() async {
    await s.reload();
    return (s.lastBackgroundRun ?? 0) >= since;
  }, within: const Duration(seconds: 30));
  expect(ran, isTrue, reason: 'the worker never ran');
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  // The CLI added "Worker task" and "Worker late" (a timed task ten minutes
  // ago) and synced. Workmanager runs the real task: it syncs, so the tasks
  // appear, and replans, so the late one is in the shade.
  testWidgets('worker_syncs_and_replans', (tester) async {
    final (engine, plugin) = await _boot();
    final started = DateTime.now().millisecondsSinceEpoch;
    await Workmanager().initialize(callbackDispatcher);
    await Workmanager().registerOneOffTask(
      'test.worker_syncs',
      syncTaskName,
      initialDelay: Duration.zero,
    );
    final synced = await _eventually(
      () async => _titles(engine).contains('Worker task'),
    );
    expect(synced, isTrue, reason: 'the worker did not sync');
    await _expectWorkerRan(started);
    final late = await _eventually(
      () async => (await _active(plugin)).contains('Late: Worker late'),
    );
    expect(late, isTrue, reason: 'the worker did not replan');
  });

  // The app is running (same process, so the same engine) while the worker
  // runs; an edit made at that moment succeeds, and the engine was opened
  // once.
  testWidgets('worker_while_foreground_shares_engine', (tester) async {
    final (engine, _) = await _boot();
    unawaited(app.main());
    var up = false;
    for (var i = 0; i < 60 && !up; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      up = app.debugNotificationResponder != null &&
          find.byType(MaterialApp).evaluate().isNotEmpty;
    }
    expect(up, isTrue, reason: 'the app did not start');
    final before = rust.revision().toInt();
    final started = DateTime.now().millisecondsSinceEpoch;

    await Workmanager().registerOneOffTask(
      'test.worker_foreground',
      syncTaskName,
      initialDelay: Duration.zero,
    );
    // Edits through the app's own engine while the worker starts and runs.
    for (var i = 0; i < 5; i++) {
      await _addTask(engine, 'Edit $i');
      await tester.pump(const Duration(milliseconds: 300));
    }
    final done = await _eventually(
      () async => _titles(engine).contains('Worker task'),
    );
    expect(done, isTrue, reason: 'the worker did not sync');
    final titles = _titles(engine);
    for (var i = 0; i < 5; i++) {
      expect(titles, contains('Edit $i'));
    }
    await _expectWorkerRan(started);
    expect(rust.revision().toInt(), greaterThanOrEqualTo(before + 5));
    expect(rust.debugOpenCount(), 1);
  });

  // The synced CLI task "Action task" is completed by the notification action
  // handler, as it runs when the app is not. The host then checks that the
  // completion reached the server.
  testWidgets('action_mark_completed_completes_and_syncs', (tester) async {
    final (engine, _) = await _boot();
    await engine.sync(e2eKey()!);
    final today = DateTime.now().toIso8601String().substring(0, 10);
    final id = engine
        .listView(const ListKeyDto.myTasks(), today)
        .open
        .firstWhere((n) => n.task.title == 'Action task')
        .task
        .id;
    await reminderBackgroundHandler(
      NotificationResponse(
        notificationResponseType:
            NotificationResponseType.selectedNotificationAction,
        actionId: actionComplete,
        payload: id,
      ),
    );
    expect(engine.task(id)!.completed, isTrue);
    // The handler synced: nothing is left to push.
    final again = await engine.sync(e2eKey()!);
    expect(again.changed, isFalse);
  });

  // The key's URL is a closed port: the run still succeeds and posts nothing.
  testWidgets('unreachable_worker_is_silent', (tester) async {
    final (engine, plugin) = await _boot();
    await plugin.cancelAll();
    await expectLater(
      engine.sync(e2eKey()!),
      throwsA(
        isA<PrioException>().having((e) => e.kind, 'kind', 'sync_unreachable'),
      ),
    );
    expect(await runSyncTask(), isTrue);
    final started = DateTime.now().millisecondsSinceEpoch;
    // Through Workmanager too: the dispatcher's result must be success.
    await Workmanager().initialize(callbackDispatcher);
    await Workmanager().registerOneOffTask(
      'test.worker_unreachable',
      syncTaskName,
      initialDelay: Duration.zero,
    );
    await _expectWorkerRan(started);
    await Future<void>.delayed(const Duration(seconds: 10));
    expect(await _active(plugin), isEmpty);
  });
}

