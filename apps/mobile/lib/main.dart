import 'dart:async';
import 'dart:io';

import 'package:dynamic_color/dynamic_color.dart';
import 'package:flutter/material.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:go_router/go_router.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';
import 'package:timezone/data/latest.dart' as tzdata;

import 'src/account/account_service.dart';
import 'src/account/device_name.dart';
import 'src/account/signin.dart';
import 'src/background/background.dart';
import 'src/background/pending_actions.dart';
import 'src/boot_guard.dart';
import 'src/core/engine.dart';
import 'src/debug_seed.dart';
import 'src/reminders/notification_responder.dart';
import 'src/reminders/notifier.dart';
import 'src/reminders/permissions.dart';
import 'src/reminders/reminder_scheduler.dart';
import 'src/reminders/reschedule.dart';
import 'src/rust/api/types.dart';
import 'src/state/clock.dart';
import 'src/state/device_tz.dart';
import 'src/state/secret_store.dart';
import 'src/state/settings.dart';
import 'src/state/sync_controller.dart';
import 'src/state/views.dart';
import 'src/util/bounded.dart';
import 'src/ui/home/home_screen.dart';
import 'src/ui/lists/new_list_screen.dart';
import 'src/ui/account/account_screen.dart';
import 'src/ui/account/change_password_screen.dart';
import 'src/ui/account/key_panel.dart' show keyAdoptedText;
import 'src/ui/account/sign_in_flow.dart' show SignInStart;
import 'src/ui/account/token_screen.dart';
import 'src/ui/onboarding/create_key_screen.dart';
import 'src/ui/onboarding/join_flow.dart';
import 'src/ui/onboarding/welcome_screen.dart';
import 'src/ui/settings/permissions_screen.dart';
import 'src/ui/settings/settings_screen.dart';
import 'src/ui/common/undo_snackbar.dart';
import 'src/ui/device_io.dart';
import 'src/ui/scope.dart';
import 'src/ui/task/task_detail_screen.dart';
import 'src/ui/theme.dart';

/// Opening the store waits on the engine's one open lock.
const _openLimit = Duration(seconds: 30);

/// The handler a notification tap or action goes to, for the on-device test
/// that taps without driving the shade.
@visibleForTesting
NotificationResponder? debugNotificationResponder;

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  // A failed or timed-out bootstrap shows "Prio couldn't start" with a retry,
  // never a blank app.
  await guardedBoot(_boot, show: runApp);
}

Future<void> _boot() async {
  // Every wait before the first frame is bounded and named in the log: one
  // that never answered would leave the app on its splash screen.
  const step = Duration(seconds: 20);
  await bounded('initRust', initRust(), step);
  tzdata.initializeTimeZones();
  final support = await bounded(
    'app directory',
    getApplicationSupportDirectory(),
    step,
  );
  final dir = Directory('${support.path}/prio')..createSync(recursive: true);
  final String zone;
  try {
    zone = (await bounded(
      'device time zone',
      FlutterTimezone.getLocalTimezone(),
      step,
    )).identifier;
  } on TimeoutException {
    // Fall back to UTC; the resume handler reads the zone again.
    return _start(dir, 'UTC');
  }
  return _start(dir, zone);
}

Future<void> _start(Directory dir, String deviceZone) async {
  // An unknown zone name falls back to UTC rather than failing every boot.
  final zone = usableZone(deviceZone);
  final engine = RustEngineApi();
  await bounded('open engine', engine.open(dir.path, zone), _openLimit);

  final settings = await bounded(
    'load settings',
    AppSettings.load(),
    const Duration(seconds: 20),
  );
  if (const bool.fromEnvironment('PRIO_SEED')) {
    await seedForDebug(engine, settings);
  }
  final secrets = SecretStore(settings);
  try {
    await bounded('secret store read', () async {
      // The mode needs to know whether a legacy `prio1:` key is stored.
      await secrets.legacyKey.refreshFlag();
      // Until Task 10, for the legacy key only.
      await Future.wait([
        backfillLastClientId(settings, secrets, engine.keyClientId),
        // An install from before the server setting: offline, from the key.
        backfillServerUrl(settings, secrets, engine),
      ]);
    }(), const Duration(seconds: 10));
  } on Object catch (e) {
    // The secure store did not answer: start anyway; a later sync reads it.
    debugPrint('boot: secret store unavailable: ${e.runtimeType}');
  }
  // The periodic background run (replan, and sync when synced) is registered
  // in both modes; local mode makes no network request.
  await setUpBackgroundSync(settings);
  const clock = Clock();
  final views = ViewsController(engine, clock);
  final sync = SyncController(engine, settings, secrets, clock);
  // Asked now, awaited only when a sign-in starts: the channel must never
  // hold up the first frame.
  final name = bounded(
    'device name',
    currentDeviceName(),
    const Duration(seconds: 5),
  ).catchError((Object _) => deviceName(null));
  final signIn = SignIn(
    engine: engine,
    settings: settings,
    secrets: secrets,
    deviceName: () => name,
  );
  final accounts = AccountService(
    engine: engine,
    settings: settings,
    secrets: secrets,
    sync: sync,
    signIn: signIn,
    clock: clock,
  );
  final deviceTz = DeviceTz(engine, initial: zone)..listen();
  // A new zone changes what "today" is; the engine's index may not change, so
  // nothing else would tell the views.
  views.followZone(deviceTz.changed);
  // Actions a background run could not do (the engine did not open in time).
  unawaited(
    replayPendingActions(engine, settings).then((ran) {
      if (ran == 0) return;
      sync.onLocalEdit();
      views.refresh();
    }),
  );

  final navKey = GlobalKey<NavigatorState>();

  // Runs [f] once the router's navigator exists (a cold start from a
  // notification gets here before the first frame).
  void whenReady(void Function(BuildContext context) f, [int tries = 100]) {
    final c = navKey.currentContext;
    if (c != null) {
      f(c);
    } else if (tries > 0) {
      Timer(const Duration(milliseconds: 100), () => whenReady(f, tries - 1));
    }
  }

  final permissions = Permissions(
    settings,
    const PlatformPermissions(),
    // Only ask while the app is on screen.
    context: () {
      final state = WidgetsBinding.instance.lifecycleState;
      final onScreen = state == null || state == AppLifecycleState.resumed;
      return onScreen ? navKey.currentContext : null;
    },
  );
  final plugin = FlutterLocalNotificationsPlugin();
  final responder = NotificationResponder(
    dismiss: (id) => plugin.cancel(id: id),
    openTask: (id) => whenReady((c) {
      final router = GoRouter.of(c);
      router.go('/');
      router.push('/task/$id');
    }),
    reschedule: (id) => whenReady((c) => showRescheduleSheet(c, id)),
    complete: (id) async {
      await engine.exec(CommandDto.complete(id: id));
      sync.onLocalEdit();
      views.refresh();
    },
  );
  debugNotificationResponder = responder;
  final notifier = LocalNotifier(plugin);
  final reminders = ReminderScheduler(
    engine,
    settings,
    notifier,
    clock,
    permissions: permissions,
  )..start(synced: sync.synced, zoneChanged: deviceTz.changed);

  AppLifecycleListener(
    onResume: () async {
      // A background run may have changed the reminder bookkeeping.
      try {
        await settings.reload();
      } on Object {
        // Keep what is in memory.
      }
      try {
        await deviceTz.apply();
      } on Object {
        // Keep the old zone; refresh anyway.
      }
      views.refresh();
      sync.onResume();
      unawaited(reminders.replan().catchError((_) {}));
    },
    onPause: sync.onPause,
  );
  // The app starts in the foreground and gets no resume event for that.
  sync.onResume();
  unawaited(reminders.replan().catchError((_) {}));

  runApp(
    PrioApp(
      engine: engine,
      settings: settings,
      views: views,
      sync: sync,
      clock: clock,
      secrets: secrets,
      accounts: accounts,
      signIn: signIn,
      permissions: permissions,
      navigatorKey: navKey,
      hooks: AppHooks(
        onLeftWelcome: () => unawaited(permissions.ensureNotifications()),
        onOpenPermissions: () =>
            whenReady((c) => GoRouter.of(c).push('/settings/permissions')),
      ),
    ),
  );

  // The plugin starts after the first frame so a slow platform channel can
  // never hold up the splash; the notifier's operations wait for it. The
  // first plan ran before there was a screen to ask for permissions on, so it
  // runs again here.
  WidgetsBinding.instance.addPostFrameCallback((_) async {
    try {
      await notifier
          .init(responder.handle, onBackground: reminderBackgroundHandler)
          .timeout(const Duration(seconds: 20));
      unawaited(reminders.replan().catchError((_) {}));
      // The notification that launched the app, if one did.
      final launch = await plugin.getNotificationAppLaunchDetails();
      final first = launch?.notificationResponse;
      if (launch != null && launch.didNotificationLaunchApp && first != null) {
        responder.handle(first);
      }
    } on Object catch (e) {
      debugPrint('notifications unavailable: ${e.runtimeType}');
    }
  });
}

class PrioApp extends StatefulWidget {
  final EngineApi engine;
  final AppSettings settings;
  final ViewsController views;
  final SyncController sync;
  final Clock clock;
  final SecretStore secrets;
  final AccountService accounts;
  final SignIn signIn;
  final DeviceIo io;
  final AppHooks hooks;
  final TaskActions actions;
  final Permissions? permissions;
  final GlobalKey<NavigatorState>? navigatorKey;

  const PrioApp({
    super.key,
    required this.engine,
    required this.settings,
    required this.views,
    required this.sync,
    this.clock = const Clock(),
    required this.secrets,
    required this.accounts,
    required this.signIn,
    this.io = const PlatformIo(),
    this.hooks = const AppHooks(),
    this.actions = const TaskActions(),
    this.permissions,
    this.navigatorKey,
  });

  @override
  State<PrioApp> createState() => _PrioAppState();
}

/// Notifies only when the device mode changes. The router re-reads its
/// location on every notification, which must not happen for each unrelated
/// setting (a page popped at the same time would come back).
class _ModeListenable extends ChangeNotifier {
  _ModeListenable(this._settings) : _mode = _settings.mode {
    _settings.addListener(_changed);
  }

  final AppSettings _settings;
  DeviceMode _mode;

  void _changed() {
    if (_settings.mode == _mode) return;
    _mode = _settings.mode;
    notifyListeners();
  }

  @override
  void dispose() {
    _settings.removeListener(_changed);
    super.dispose();
  }
}

/// The pages Welcome opens to sign in, create an account or use a code.
const _signInRoutes = {'/signin', '/signup', '/code'};

class _PrioAppState extends State<PrioApp> {
  late final _ModeListenable _mode = _ModeListenable(widget.settings);
  late DeviceMode _lastMode;

  /// The app's snackbars outside any one page (the key notice).
  final _messenger = GlobalKey<ScaffoldMessengerState>();

  @override
  void initState() {
    super.initState();
    _lastMode = widget.settings.mode;
    _mode.addListener(_modeChanged);
    widget.sync.addListener(_synced);
  }

  /// After a sync: that a pending key replacement turned out to have gone
  /// through (settled by the sync), and how many of this device's changes it
  /// added, once (the web's `useChangesAddedNotice`).
  void _synced() {
    final settled = widget.sync.takeKeySettled();
    final applied = widget.sync.takeApplied();
    final added = applied != null && applied > 0 ? changesAdded(applied) : null;
    final String text;
    if (settled == KeySettled.adopted) {
      text = added == null ? keyAdoptedText : '$keyAdoptedText $added';
    } else if (added != null) {
      text = added;
    } else {
      return;
    }
    final m = _messenger.currentState;
    if (m != null) showNote(m, text);
  }

  /// Leaving Welcome is seen here, however it happens (a sign-in may finish
  /// after its page was popped).
  void _modeChanged() {
    final mode = widget.settings.mode;
    if (_lastMode == DeviceMode.welcome && mode != DeviceMode.welcome) {
      widget.hooks.onLeftWelcome();
    }
    _lastMode = mode;
  }

  /// [_router] once built (its first redirect runs while it is built).
  GoRouter? _built;
  late final GoRouter _router = _built = GoRouter(
    navigatorKey: widget.navigatorKey,
    refreshListenable: _mode,
    redirect: (context, state) {
      final welcome = widget.settings.mode == DeviceMode.welcome;
      final at = state.matchedLocation;
      // While no mode is chosen only the welcome page and the sign-in pages
      // it opens are reachable.
      if (welcome &&
          at != '/welcome' &&
          !_signInRoutes.contains(at) &&
          !at.startsWith('/pair/')) {
        return '/welcome';
      }
      // A sign-in from Welcome stores the mode before its last step (the
      // unconfirmed one) and leaves by itself.
      if (!welcome && at == '/welcome' && !_signingIn()) return '/';
      return null;
    },
    routes: [
      GoRoute(path: '/', builder: (_, _) => const HomeScreen()),
      GoRoute(path: '/lists/new', builder: (_, _) => const NewListScreen()),
      GoRoute(
        path: '/task/:id',
        builder: (_, s) => TaskDetailScreen(s.pathParameters['id']!),
      ),
      GoRoute(path: '/settings', builder: (_, _) => const SettingsScreen()),
      GoRoute(
        path: '/settings/permissions',
        builder: (_, _) => const PermissionsScreen(),
      ),
      GoRoute(
        path: '/settings/account',
        builder: (_, _) => const AccountScreen(),
      ),
      GoRoute(
        path: '/settings/account/password',
        builder: (_, s) => ChangePasswordScreen(
          email: s.extra is String ? s.extra! as String : '',
        ),
      ),
      GoRoute(
        path: '/settings/account/token',
        builder: (_, _) => const TokenScreen(),
      ),
      GoRoute(
        path: '/settings/signin',
        builder: (_, _) => const SettingsSignIn(SignInStart.signIn),
      ),
      GoRoute(
        path: '/settings/signup',
        builder: (_, _) => const SettingsSignIn(SignInStart.create),
      ),
      GoRoute(
        path: '/settings/code',
        builder: (_, _) => const SettingsSignIn(SignInStart.code),
      ),
      GoRoute(path: '/welcome', builder: (_, _) => const WelcomeScreen()),
      GoRoute(
        path: '/signin',
        builder: (_, _) => const WelcomeSignIn(SignInStart.signIn),
      ),
      GoRoute(
        path: '/signup',
        builder: (_, _) => const WelcomeSignIn(SignInStart.create),
      ),
      GoRoute(
        path: '/code',
        builder: (_, _) => const WelcomeSignIn(SignInStart.code),
      ),
      GoRoute(path: '/pair/create', builder: (_, _) => const CreateKeyScreen()),
      GoRoute(path: '/pair/join', builder: (_, _) => const JoinFlow()),
    ],
  );

  /// A sign-in page is open over Welcome.
  bool _signingIn() =>
      _built?.routerDelegate.currentConfiguration.matches.any(
        (m) => _signInRoutes.contains(m.matchedLocation),
      ) ??
      false;

  @override
  void dispose() {
    widget.sync.removeListener(_synced);
    _router.dispose();
    _mode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return DynamicColorBuilder(
      builder: (light, dark) => ListenableBuilder(
        listenable: widget.settings,
        builder: (context, _) => MaterialApp.router(
          scaffoldMessengerKey: _messenger,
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
            secrets: widget.secrets,
            accounts: widget.accounts,
            signIn: widget.signIn,
            io: widget.io,
            hooks: widget.hooks,
            actions: widget.actions,
            permissions: widget.permissions,
            child: child!,
          ),
        ),
      ),
    );
  }
}
