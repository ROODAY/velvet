// On-device checks of the background sync and the notification action.
// `tool/e2e.sh worker_syncs | worker_foreground | action_complete |
// worker_unreachable` run them one by one with the host-side parts (the CLI,
// permissions). Every wait is bounded.
@Timeout(Duration(minutes: 8))
library;

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:velvet/main.dart' as app;
import 'package:velvet/src/background/background.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/reminders/notifier.dart';
import 'package:velvet/src/rust/api/engine.dart' as rust;
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/task/task_detail_screen.dart';
import 'package:workmanager/workmanager.dart';

import 'marker.dart';
import 'support.dart';
import 'test_log.dart';

/// Brings the engine up as the app does and signs the device in with the
/// e2e setup code. [server] replaces the server setting afterwards (a closed
/// port: the session stays, its server is gone).
Future<(BackgroundContext, FlutterLocalNotificationsPlugin)> _boot({
  String? server,
}) async {
  // The host (tool/e2e.sh) grants this once flutter has installed the app.
  for (var i = 0; i < 40 && !await Permission.notification.isGranted; i++) {
    await Future<void>.delayed(const Duration(seconds: 1));
  }
  // The same factory the background isolates use.
  final c = await BackgroundContext.open();
  final code = e2eCode();
  expect(code, isNotNull, reason: 'run through tool/e2e.sh');
  await signInWithCodeTo(c.engine, c.settings, c.secrets, code!);
  expect(c.settings.mode, DeviceMode.synced);
  if (server != null) c.settings.serverUrl = server;
  // Writes behind: let them reach the platform before another isolate reads.
  await Future<void>.delayed(const Duration(seconds: 1));
  final plugin = FlutterLocalNotificationsPlugin();
  return (c, plugin);
}

RustEngineApi _engine(BackgroundContext c) => c.engine as RustEngineApi;

Future<SyncResultDto> _sync(BackgroundContext c) =>
    syncStoredSession(c.engine, c.settings, c.secrets);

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
  if (skipHostDriven('background')) return;

  // The CLI added "Worker task" and "Worker late" (a timed task ten minutes
  // ago) and synced. Workmanager runs the real task: it syncs, so the tasks
  // appear, and replans, so the late one is in the shade.
  loggedTestWidgets('worker_syncs_and_replans', (tester) async {
    final (c, plugin) = await _boot();
    final engine = _engine(c);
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
  // runs; a real UI edit made at that moment succeeds, and the engine was
  // opened once.
  loggedTestWidgets('worker_while_foreground_shares_engine', (tester) async {
    final (c, _) = await _boot();
    final engine = _engine(c);
    unawaited(app.main());
    var up = false;
    for (var i = 0; i < 120 && !up; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      up = find.byTooltip('Create new task').evaluate().isNotEmpty;
    }
    expect(up, isTrue, reason: 'the app did not reach Home');
    final before = rust.revision().toInt();
    final started = DateTime.now().millisecondsSinceEpoch;

    // Open the add sheet and type, then start the worker and save while it
    // runs.
    await tester.tap(find.byTooltip('Create new task'));
    await tester.pump(const Duration(seconds: 1));
    await tester.enterText(
      find.widgetWithText(TextField, 'New task'),
      'UI edit',
    );
    await tester.pump(const Duration(milliseconds: 300));
    await Workmanager().registerOneOffTask(
      'test.worker_foreground',
      syncTaskName,
      initialDelay: Duration.zero,
    );
    await tester.tap(find.widgetWithText(TextButton, 'Save'));
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 250));
    }

    // The UI's task and the worker's synced CLI task are both there.
    final done = await _eventually(() async {
      await tester.pump(const Duration(milliseconds: 250));
      final t = _titles(engine);
      return t.contains('UI edit') && t.contains('Worker task');
    });
    expect(done, isTrue, reason: 'UI edit or worker sync is missing');
    await _expectWorkerRan(started);
    expect(rust.revision().toInt(), greaterThan(before));
    expect(rust.debugOpenCount(), 1);
  });

  // The synced CLI task "Action task" is completed by the notification action
  // handler, as it runs when the app is not. The host then checks that the
  // completion reached the server.
  loggedTestWidgets('action_mark_completed_completes_and_syncs', (
    tester,
  ) async {
    final (c, _) = await _boot();
    final engine = _engine(c);
    await _sync(c);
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
    final again = await _sync(c);
    expect(again.changed, isFalse);
  });

  // The server setting is a closed port (the session stays): the run still
  // succeeds and posts nothing.
  loggedTestWidgets('unreachable_worker_is_silent', (tester) async {
    final (c, plugin) = await _boot(server: 'http://10.0.2.2:9');
    await plugin.cancelAll();
    await expectLater(
      _sync(c),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'sync_unreachable'),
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

  // After a worker run with the app open, a tap on the worker's notification
  // must still open the task: the worker's notifier must not have replaced
  // the app's tap callback. The host taps the notification in the shade once
  // it sees the marker.
  loggedTestWidgets('tap_after_worker_opens_task', (tester) async {
    final (_, plugin) = await _boot();
    unawaited(app.main());
    var up = false;
    for (var i = 0; i < 120 && !up; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      up = find.byTooltip('Create new task').evaluate().isNotEmpty;
    }
    expect(up, isTrue, reason: 'the app did not reach Home');
    final started = DateTime.now().millisecondsSinceEpoch;
    await Workmanager().registerOneOffTask(
      'test.worker_tap',
      syncTaskName,
      initialDelay: Duration.zero,
    );
    await _expectWorkerRan(started);
    final posted = await _eventually(() async {
      await tester.pump(const Duration(milliseconds: 250));
      return (await _active(plugin)).contains('Late: Worker late');
    });
    expect(posted, isTrue, reason: 'no notification');
    await marker('TAP-NOW');
    var open = false;
    for (var i = 0; i < 240 && !open; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      open = find.byType(TaskDetailScreen).evaluate().isNotEmpty;
    }
    expect(open, isTrue, reason: 'the tap did not open the task');
  });
}
