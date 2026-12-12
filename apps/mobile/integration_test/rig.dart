// A booted engine with the app's own controllers, for the on-device sync and
// performance tests. Not a test file.
import 'dart:async';
import 'dart:io';

import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/clock.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import 'support.dart';

export 'marker.dart';

/// Prints a marker the host script (`tool/e2e.sh`) waits for.

class Rig {
  Rig(this.engine, this.settings, this.secrets, this.sync);

  final RustEngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final SyncController sync;

  String get today => DateTime.now().toIso8601String().substring(0, 10);

  ListViewDto view([ListKeyDto key = const ListKeyDto.myTasks()]) =>
      engine.listView(key, today);

  /// Open top-level titles, in the engine's order.
  List<String> open([ListKeyDto key = const ListKeyDto.myTasks()]) => [
    for (final n in view(key).open) n.task.title,
  ];

  /// Completed titles.
  List<String> completed([ListKeyDto key = const ListKeyDto.myTasks()]) => [
    for (final t in view(key).completed) t.title,
  ];

  /// Every title, open and completed, subtasks included.
  List<String> all([ListKeyDto key = const ListKeyDto.myTasks()]) {
    final v = view(key);
    return [
      for (final n in v.open) ...[
        n.task.title,
        for (final s in n.subtasks) s.title,
      ],
      for (final t in v.completed) t.title,
    ];
  }

  Future<String> add(String title, {WhenDto? when}) async {
    final out = await engine.exec(
      CommandDto.addTask(
        NewTaskDto(
          list: const ListKeyDto.myTasks(),
          title: title,
          details: '',
          starred: false,
          when: when,
        ),
      ),
    );
    return (out as CommandOutputDto_Task).field0;
  }

  String idOfOpen(String title) =>
      view().open.firstWhere((n) => n.task.title == title).task.id;

  /// The server of the `tool/e2e.sh` run.
  String get server => e2eServer()!;

  /// What the Join screen does: check, join (syncing held), keep the key and
  /// server. Returns the check so a test can assert on what the two sides
  /// held.
  Future<JoinCheckDto> join(String key, {JoinModeDto? mode}) async {
    final check = await engine.checkJoin(server, key, settings.lastClientId);
    await sync.holdForJoin(() async {
      await engine.join(server, key, settings.lastClientId, mode);
      await secrets.legacyKey.write(key);
      settings.serverUrl = server;
      settings.lastClientId = engine.keyClientId(key);
    });
    settings.mode = DeviceMode.synced;
    return check;
  }
}

/// Opens the engine over the app's own directory, like `main()` does. One
/// engine per process: a test file runs one scenario per `flutter test` run.
Future<Rig> bootRig() async {
  await initRust();
  tzdata.initializeTimeZones();
  final support = await getApplicationSupportDirectory();
  final dir = Directory('${support.path}/prio')..createSync(recursive: true);
  final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
  tz.setLocalLocation(tz.getLocation(zone));
  final engine = RustEngineApi();
  await engine.open(dir.path, zone);
  final settings = await AppSettings.load();
  final secrets = SecretStore(settings);
  await secrets.legacyKey.refreshFlag();
  final sync = SyncController(
    engine,
    settings,
    secrets,
    const Clock(),
    debounce: const Duration(milliseconds: 200),
    interval: const Duration(seconds: 3),
  );
  return Rig(engine, settings, secrets, sync);
}

/// Polls [check] every half second until it holds, for at most [within].
Future<bool> eventually(
  FutureOr<bool> Function() check, {
  Duration within = const Duration(seconds: 90),
}) async {
  final end = DateTime.now().add(within);
  while (DateTime.now().isBefore(end)) {
    if (await check()) return true;
    await Future<void>.delayed(const Duration(milliseconds: 500));
  }
  return await check();
}
