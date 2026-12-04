import 'dart:io';

import 'package:dynamic_color/dynamic_color.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import 'src/core/engine.dart';
import 'src/debug_seed.dart';
import 'src/state/clock.dart';
import 'src/state/device_tz.dart';
import 'src/state/key_store.dart';
import 'src/state/settings.dart';
import 'src/state/sync_controller.dart';
import 'src/state/views.dart';
import 'src/ui/home/home_screen.dart';
import 'src/ui/lists/new_list_screen.dart';
import 'src/ui/placeholders.dart';
import 'src/ui/scope.dart';
import 'src/ui/task/task_detail_screen.dart';
import 'src/ui/theme.dart';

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
  if (const bool.fromEnvironment('PRIO_SEED')) {
    await seedForDebug(engine, settings);
  }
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

  runApp(
    PrioApp(
      engine: engine,
      settings: settings,
      views: views,
      sync: sync,
      clock: clock,
    ),
  );
}

class PrioApp extends StatefulWidget {
  final EngineApi engine;
  final AppSettings settings;
  final ViewsController views;
  final SyncController sync;
  final Clock clock;
  final TaskActions actions;

  const PrioApp({
    super.key,
    required this.engine,
    required this.settings,
    required this.views,
    required this.sync,
    this.clock = const Clock(),
    this.actions = const TaskActions(),
  });

  @override
  State<PrioApp> createState() => _PrioAppState();
}

class _PrioAppState extends State<PrioApp> {
  late final GoRouter _router = GoRouter(
    refreshListenable: widget.settings,
    redirect: (context, state) {
      final welcome = widget.settings.mode == DeviceMode.welcome;
      final at = state.matchedLocation;
      if (welcome && at != '/welcome') return '/welcome';
      if (!welcome && at == '/welcome') return '/';
      return null;
    },
    routes: [
      GoRoute(path: '/', builder: (_, _) => const HomeScreen()),
      GoRoute(path: '/lists/new', builder: (_, _) => const NewListScreen()),
      GoRoute(
        path: '/task/:id',
        builder: (_, s) => TaskDetailScreen(s.pathParameters['id']!),
      ),
      GoRoute(
        path: '/settings',
        builder: (_, _) => const SettingsPlaceholder(),
      ),
      GoRoute(path: '/welcome', builder: (_, _) => const WelcomePlaceholder()),
    ],
  );

  @override
  void dispose() {
    _router.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return DynamicColorBuilder(
      builder: (light, dark) => ListenableBuilder(
        listenable: widget.settings,
        builder: (context, _) => MaterialApp.router(
          title: 'Prio',
          theme: buildTheme(Brightness.light, light),
          darkTheme: buildTheme(Brightness.dark, dark),
          themeMode: switch (widget.settings.theme) {
            ThemeChoice.system => ThemeMode.system,
            ThemeChoice.light => ThemeMode.light,
            ThemeChoice.dark => ThemeMode.dark,
          },
          routerConfig: _router,
          builder: (context, child) => PrioScope(
            engine: widget.engine,
            settings: widget.settings,
            views: widget.views,
            sync: widget.sync,
            clock: widget.clock,
            actions: widget.actions,
            child: child!,
          ),
        ),
      ),
    );
  }
}
