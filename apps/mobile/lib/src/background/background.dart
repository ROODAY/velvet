import 'dart:async';
import 'dart:io';
import 'dart:ui' show DartPluginRegistrant;

import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:workmanager/workmanager.dart';

import '../account/session_sync.dart';
import '../core/engine.dart';
import '../reminders/notifier.dart';
import '../reminders/reminder_scheduler.dart';
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/secret_store.dart';
import '../state/settings.dart';
import '../util/bounded.dart';
import '../state/device_tz.dart';
import 'pending_actions.dart';

/// The Workmanager task name and the unique name of the periodic request.
const syncTaskName = 'prio.sync';

/// Everything a background isolate needs, built without any Flutter UI state:
/// the settings from SharedPreferences, the secret store, the process-wide
/// engine (the same directory the app uses; `open` is a no-op if it is
/// already open) and the reminder scheduler.
class BackgroundContext {
  /// [open] builds the real one; tests pass fakes.
  @visibleForTesting
  BackgroundContext(this.engine, this.settings, this.secrets, this.scheduler);

  final EngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final ReminderScheduler scheduler;

  static Future<BackgroundContext> open() async {
    DartPluginRegistrant.ensureInitialized();
    // Each wait is bounded and named in the log: a background run that never
    // answered would hold the worker (and the engine's open lock) for ever.
    const step = Duration(seconds: 20);
    await bounded('initRust', initRust(), step);
    tzdata.initializeTimeZones();
    final support = await bounded(
      'app directory',
      getApplicationSupportDirectory(),
      step,
    );
    final dir = Directory('${support.path}/prio')..createSync(recursive: true);
    final zone = usableZone(
      (await bounded(
        'device time zone',
        FlutterTimezone.getLocalTimezone(),
        step,
      )).identifier,
    );
    final engine = RustEngineApi();
    await bounded('open engine', engine.open(dir.path, zone), step);
    // The process may be alive from an earlier run, with the engine opened in
    // another zone: `open` is then a no-op, so apply the device's zone.
    try {
      await bounded('set time zone', engine.setTz(zone), step);
    } on Object catch (e) {
      debugPrint('background setTz failed: ${e.runtimeType}');
    }
    final settings = await bounded('load settings', AppSettings.load(), step);
    final secrets = SecretStore(settings);
    try {
      // The mode needs to know whether a legacy `prio1:` key is stored.
      await bounded('secret store read', secrets.legacyKey.refreshFlag(), step);
    } on Object catch (e) {
      debugPrint('background secret store unavailable: ${e.runtimeType}');
    }
    final notifier = LocalNotifier(FlutterLocalNotificationsPlugin());
    // Taps are handled by the app, not here.
    await bounded('notifier init', notifier.init((_) {}), step);
    final scheduler = ReminderScheduler(
      engine,
      settings,
      notifier,
      const Clock(),
    );
    return BackgroundContext(engine, settings, secrets, scheduler);
  }

  /// One sync attempt when the device is in synced mode: the app's own
  /// (`syncAttempt`), with its move check. It reads every secret fresh,
  /// makes no request without a stored session, never writes a session, and
  /// never adopts a pending key.
  /// Never throws: an unreachable server (or any other failure) is normal
  /// here, the next run tries again. Only the status and the error's kind or
  /// type are logged, never its text.
  Future<void> syncIfSynced() async {
    if (settings.mode != DeviceMode.synced) return;
    try {
      // Until Task 10: a legacy key's missing server, from the key.
      await backfillServerUrl(settings, secrets, engine);
      final a = await syncAttempt(
        SessionDeps(
          engine: engine,
          settings: settings,
          secrets: secrets,
          background: true,
        ),
      );
      if (a.status != SyncStatus.idle) {
        debugPrint(
          'background sync: ${a.status.name}'
          '${a.failure == null ? '' : ' (${a.failure})'}',
        );
      }
    } on Object catch (e) {
      debugPrint('background sync failed: ${e.runtimeType}');
    }
  }

  /// Plans and arms reminders; failures are logged by type only.
  Future<void> replan() async {
    try {
      await scheduler.replan();
    } on Object catch (e) {
      debugPrint('background replan failed: ${e.runtimeType}');
    }
  }
}

/// One run of the `prio.sync` task: open the engine, sync when synced,
/// replan. Always succeeds: an unreachable server posts nothing and returns
/// success, so the retry comes at the next period.
Future<bool> runSyncTask() async {
  try {
    final c = await BackgroundContext.open();
    c.settings.lastBackgroundRun = DateTime.now().millisecondsSinceEpoch;
    await replayPendingActions(c.engine, c.settings);
    await c.syncIfSynced();
    await c.replan();
  } on Object catch (e) {
    debugPrint('background task failed: ${e.runtimeType}');
  }
  return true;
}

/// "Mark completed" from the shade: complete the task, sync when synced, and
/// replan so the notification set matches.
Future<void> runNotificationAction(
  NotificationResponse response, {
  Future<BackgroundContext> Function() open = BackgroundContext.open,
  Future<AppSettings> Function() loadSettings = AppSettings.load,
}) async {
  if (response.actionId != actionComplete) return;
  final id = response.payload;
  if (id == null || id.isEmpty) return;
  final BackgroundContext c;
  try {
    c = await open();
  } on Object catch (e) {
    // The engine did not open in time. Keep the action for the next start,
    // worker run or action instead of dropping it.
    debugPrint('Mark completed deferred: ${e.runtimeType}');
    try {
      final s = await bounded(
        'load settings',
        loadSettings(),
        const Duration(seconds: 20),
      );
      await s.addPendingAction(completeAction(id));
    } on Object catch (e2) {
      debugPrint('Mark completed could not be kept: ${e2.runtimeType}');
    }
    return;
  }
  try {
    await replayPendingActions(c.engine, c.settings);
    await c.engine.exec(CommandDto.complete(id: id));
    await c.syncIfSynced();
    await c.replan();
  } on Object catch (e) {
    debugPrint('Mark completed failed: ${e.runtimeType}');
  }
}

/// Initialises Workmanager and keeps the periodic run registered. It runs in
/// both modes: the reminder replan must always happen (timers are armed only a
/// week ahead), and the sync step is skipped in local mode. A failing
/// initialise (logged by type) does not skip the mode listener: the
/// registration itself logs and swallows its own failures.
Future<void> setUpBackgroundSync(
  AppSettings settings, {
  Future<void> Function()? initialize,
  Future<void> Function(AppSettings, {required bool replace})? apply,
}) async {
  final doApply = apply ?? applyBackgroundSync;
  try {
    await bounded(
      'workmanager init',
      initialize != null
          ? initialize()
          : Workmanager().initialize(callbackDispatcher),
      const Duration(seconds: 10),
    );
  } on Object catch (e) {
    debugPrint('background sync unavailable: ${e.runtimeType}');
  }
  var syncedBefore = settings.mode == DeviceMode.synced;
  settings.addListener(() {
    final synced = settings.mode == DeviceMode.synced;
    if (synced == syncedBefore) return;
    syncedBefore = synced;
    // The network requirement follows the mode, so the request is replaced.
    unawaited(doApply(settings, replace: true));
  });
  unawaited(doApply(settings, replace: false));
}

/// "Mark completed" arrives here, on a background isolate of the app's one
/// process (also when the app is not running).
@pragma('vm:entry-point')
Future<void> reminderBackgroundHandler(NotificationResponse response) =>
    runNotificationAction(response);

/// The Workmanager entry point (its own isolate).
@pragma('vm:entry-point')
void callbackDispatcher() {
  Workmanager().executeTask((task, input) async {
    if (task != syncTaskName) return true;
    return runSyncTask();
  });
}

/// Whether the periodic run needs a network: only to sync.
bool backgroundNeedsNetwork(DeviceMode mode) => mode == DeviceMode.synced;

/// Registers the periodic run: every 15 minutes (the Android minimum), in
/// both modes. With a network only when synced (local mode makes no request,
/// and a replan must not wait for one). Kept if already registered, unless
/// [replace] (the mode changed).
Future<void> registerBackgroundSync(
  AppSettings settings, {
  bool replace = false,
}) => Workmanager().registerPeriodicTask(
  syncTaskName,
  syncTaskName,
  frequency: const Duration(minutes: 15),
  constraints: Constraints(
    networkType: backgroundNeedsNetwork(settings.mode)
        ? NetworkType.connected
        : NetworkType.notRequired,
  ),
  existingWorkPolicy: replace
      ? ExistingPeriodicWorkPolicy.update
      : ExistingPeriodicWorkPolicy.keep,
);

/// Keeps the periodic request registered. Logs and swallows failures.
Future<void> applyBackgroundSync(
  AppSettings settings, {
  required bool replace,
}) async {
  try {
    await registerBackgroundSync(settings, replace: replace);
  } on Object catch (e) {
    debugPrint('background sync registration failed: ${e.runtimeType}');
  }
}
