import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import 'src/core/engine.dart';
import 'src/state/clock.dart';
import 'src/state/device_tz.dart';
import 'src/state/key_store.dart';
import 'src/state/settings.dart';
import 'src/state/sync_controller.dart';
import 'src/state/views.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await initRust();
  tzdata.initializeTimeZones();
  final support = await getApplicationSupportDirectory();
  final dir = Directory('${support.path}/prio')..createSync(recursive: true);
  final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
  try {
    tz.setLocalLocation(tz.getLocation(zone));
  } on Object {
    // Unknown zone name: labels fall back to UTC.
  }
  final engine = RustEngineApi();
  await engine.open(dir.path, zone);

  final settings = await AppSettings.load();
  final keys = KeyStore();
  await backfillLastClientId(settings, keys, engine.keyClientId);
  const clock = Clock();
  final views = ViewsController(engine, clock);
  final sync = SyncController(engine, settings, keys, clock);
  final deviceTz = DeviceTz(engine, initial: zone)..listen();

  AppLifecycleListener(
    onResume: () async {
      try {
        await deviceTz.apply();
      } on Object {
        // Keep the old zone; refresh anyway.
      }
      views.refresh();
      sync.onResume();
    },
    onPause: sync.onPause,
  );
  // The app starts in the foreground and gets no resume event for that.
  sync.onResume();

  runApp(PrioApp(engine: engine, settings: settings, views: views, sync: sync));
}

class PrioApp extends StatelessWidget {
  final EngineApi engine;
  final AppSettings? settings;
  final ViewsController? views;
  final SyncController? sync;

  const PrioApp({
    super.key,
    required this.engine,
    this.settings,
    this.views,
    this.sync,
  });

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Prio',
      theme: ThemeData(colorSchemeSeed: Colors.indigo, useMaterial3: true),
      home: const Scaffold(body: Center(child: Text('Prio'))),
    );
  }
}
