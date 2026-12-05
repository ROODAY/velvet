import 'dart:ui' show DartPluginRegistrant;

import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:timezone/timezone.dart' as tz;

import '../core/engine.dart';
import '../rust/api/types.dart';

/// Action ids, as the plugin reports them back.
const actionComplete = 'complete';
const actionReschedule = 'reschedule';

const _channelTimed = 'timed';
const _channelDue = 'due';

/// The OS notifications the scheduler drives. [LocalNotifier] is the real one;
/// tests use a fake.
abstract class Notifier {
  /// Shows a notification now. [allDay] picks the channel.
  Future<void> show(
    int id,
    String title,
    String? body,
    String payload, {
    required bool allDay,
  });

  /// Schedules one for [atUtc]. [exact] asks for an exact alarm.
  Future<void> schedule(
    int id,
    String title,
    String? body,
    String payload,
    DateTime atUtc, {
    required bool exact,
    required bool allDay,
  });

  /// Cancels every scheduled (not yet shown) notification. Ones already in
  /// the shade stay.
  Future<void> cancelAll();

  /// Whether exact alarms are allowed right now.
  Future<bool> canExact();
}

/// A stable positive 31-bit id for a reminder key (FNV-1a).
int notificationId(String key) {
  var h = 0x811c9dc5;
  for (final u in key.codeUnits) {
    h = ((h ^ u) * 0x01000193) & 0xffffffff;
  }
  return h & 0x7fffffff;
}

AndroidNotificationDetails _details(bool allDay) => AndroidNotificationDetails(
  allDay ? _channelDue : _channelTimed,
  allDay ? 'Tasks due' : 'Timed tasks',
  importance: Importance.high,
  priority: Priority.high,
  icon: 'ic_stat_prio',
  category: AndroidNotificationCategory.reminder,
  autoCancel: true,
  onlyAlertOnce: true,
  visibility: NotificationVisibility.private,
  actions: const [
    AndroidNotificationAction(actionComplete, 'Mark completed'),
    AndroidNotificationAction(
      actionReschedule,
      'Reschedule',
      showsUserInterface: true,
    ),
  ],
);

/// flutter_local_notifications on Android.
class LocalNotifier implements Notifier {
  LocalNotifier(this.plugin);

  final FlutterLocalNotificationsPlugin plugin;

  /// Registers the plugin. [onResponse] gets taps and foreground actions;
  /// the background handler gets "Mark completed".
  Future<void> init(DidReceiveNotificationResponseCallback onResponse) async {
    await plugin.initialize(
      settings: const InitializationSettings(
        android: AndroidInitializationSettings('ic_stat_prio'),
      ),
      onDidReceiveNotificationResponse: onResponse,
      onDidReceiveBackgroundNotificationResponse: reminderBackgroundHandler,
    );
  }

  @override
  Future<void> show(
    int id,
    String title,
    String? body,
    String payload, {
    required bool allDay,
  }) => plugin.show(
    id: id,
    title: title,
    body: body,
    notificationDetails: NotificationDetails(android: _details(allDay)),
    payload: payload,
  );

  @override
  Future<void> schedule(
    int id,
    String title,
    String? body,
    String payload,
    DateTime atUtc, {
    required bool exact,
    required bool allDay,
  }) => plugin.zonedSchedule(
    id: id,
    title: title,
    body: body,
    scheduledDate: tz.TZDateTime.from(atUtc, tz.UTC),
    notificationDetails: NotificationDetails(android: _details(allDay)),
    androidScheduleMode: exact
        ? AndroidScheduleMode.exactAllowWhileIdle
        : AndroidScheduleMode.inexactAllowWhileIdle,
    payload: payload,
  );

  @override
  Future<void> cancelAll() => plugin.cancelAllPendingNotifications();

  @override
  Future<bool> canExact() => Permission.scheduleExactAlarm.isGranted;
}

/// "Mark completed" arrives here, on a background isolate of the app's one
/// process (also when the app is not running). It completes the task through
/// the process-wide engine. Task 9 extends it with the sync and the re-plan.
@pragma('vm:entry-point')
Future<void> reminderBackgroundHandler(NotificationResponse response) async {
  if (response.actionId != actionComplete) return;
  final id = response.payload;
  if (id == null || id.isEmpty) return;
  try {
    DartPluginRegistrant.ensureInitialized();
    await initRust();
    final support = await getApplicationSupportDirectory();
    final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
    final engine = RustEngineApi();
    // `open` is idempotent: a live engine in this process is reused.
    await engine.open('${support.path}/prio', zone);
    await engine.exec(CommandDto.complete(id: id));
  } on Object catch (e) {
    debugPrint('Mark completed failed: ${e.runtimeType}');
  }
}
