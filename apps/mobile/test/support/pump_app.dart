import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/main.dart';
import 'package:velvet/src/account/account_service.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;
import 'package:velvet/src/platform/platform_info.dart';
import 'package:velvet/src/push/push_service.dart';
import 'package:velvet/src/reminders/permissions.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
import 'package:velvet/src/state/views.dart';
import 'package:velvet/src/ui/device_io.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_engine.dart';
import 'fakes.dart';

/// 2026-12-04 10:00 UTC; the test zone is UTC.
final testNow = DateTime.utc(2026, 12, 4, 10);

/// The server setting of a synced test app.
const testServer = 'https://tasks.example.com/sync';

/// The session token and the key of a test app with an account.
final testToken = 't' * 43;
final testKey = 'k' * 43;

class TestApp {
  TestApp(
    this.engine,
    this.settings,
    this.views,
    this.sync,
    this.clock,
    this.secrets,
    this.backend,
    this.accounts,
    this.signIn,
  );
  final FakeEngineApi engine;
  final AppSettings settings;
  final ViewsController views;
  final SyncController sync;
  final FakeClock clock;
  final SecretStore secrets;
  final MemorySecretBackend backend;
  final AccountService accounts;
  final SignIn signIn;
}

ListSummaryDto summary(String name, {int open = 0, ListKeyDto? key}) =>
    ListSummaryDto(
      key:
          key ??
          (name == 'My Tasks'
              ? const ListKeyDto.myTasks()
              : ListKeyDto.named(name)),
      name: name,
      sort: SortModeDto.myOrder,
      openCount: open,
    );

TaskItemDto item(
  String title, {
  String? id,
  ListKeyDto list = const ListKeyDto.myTasks(),
  WhenDto? when,
  bool overdue = false,
  String? deadline,
  bool starred = false,
  bool completed = false,
  int? completedAt,
  RepeatRuleDto? repeat,
  WhenDto? next,
  String? repeatText,
  String details = '',
  int? nag,
  String? priority,
  List<String> tags = const [],
}) => TaskItemDto(
  id: id ?? title,
  title: title,
  details: details,
  list: list,
  when: when,
  overdue: overdue,
  deadline: deadline,
  starred: starred,
  priority: priority,
  tags: tags,
  completed: completed,
  completedAt: completedAt,
  repeat: repeat,
  next: next,
  repeatText: repeatText,
  nag: nag,
);

/// [openSubtasks] defaults to the open ones of [subs]; the core also counts
/// waiting ones and ones in other lists, which the node doesn't show.
/// [hasSubtasks] defaults to whether [subs] has any, or [openSubtasks] counts
/// any; the core also counts completed ones.
TaskNodeDto node(
  TaskItemDto t, [
  List<TaskItemDto> subs = const [],
  HeadingDto? heading,
  int? openSubtasks,
  bool? hasSubtasks,
]) => TaskNodeDto(
  task: t,
  subtasks: subs,
  openSubtasks: openSubtasks ?? subs.where((s) => !s.completed).length,
  hasSubtasks: hasSubtasks ?? (subs.isNotEmpty || (openSubtasks ?? 0) > 0),
  heading: heading,
);

ListViewDto view(
  ListSummaryDto list, {
  List<TaskNodeDto> open = const [],
  List<TaskItemDto> completed = const [],
}) => ListViewDto(list: list, open: open, completed: completed);

/// Pumps the whole app over [engine]. Scripts [FakeEngineApi] before calling.
Future<TestApp> pumpVelvet(
  WidgetTester tester,
  FakeEngineApi engine, {
  DeviceMode mode = DeviceMode.local,
  SyncStatus? status,
  ThemeChoice theme = ThemeChoice.light,

  /// The device's account: a synced device signed in to it (its session and
  /// key are [testToken] and [testKey]), or signed out with [signedIn] false.
  /// Its server is [serverUrl] or [testServer].
  AccountRecord? account,
  bool signedIn = true,
  String? lastClientId,

  /// The server setting; synced apps default to [testServer] unless
  /// [withServer] is false.
  String? serverUrl,
  bool withServer = true,
  DeviceIo io = const PlatformIo(),
  PlatformInfo? platform,
  AppHooks hooks = const AppHooks(),
  MemorySecretBackend? backend,
  Permissions? permissions,
  PushService? push,
  GlobalKey<NavigatorState>? navigatorKey,

  /// Further stored settings.
  Map<String, Object> prefs = const {},
}) async {
  tzdata.initializeTimeZones();
  tz.setLocalLocation(tz.UTC);
  SharedPreferences.setMockInitialValues({
    'mode': (account == null ? mode : DeviceMode.synced).name,
    'account': ?account?.encode(),
    'theme': theme.name,
    'lastClientId': ?lastClientId,
    'serverUrl':
        ?(serverUrl ??
        (withServer && (mode == DeviceMode.synced || account != null)
            ? testServer
            : null)),
    // The daily move check was just done.
    'lastMoveCheck': testNow.millisecondsSinceEpoch,
    ...prefs,
  });
  final settings = await AppSettings.load();
  final clock = FakeClock(testNow);
  final views = ViewsController(engine, clock);
  final store =
      backend ??
      (account != null
          ? MemorySecretBackend({
              if (signedIn) 'session': testToken,
              'encryptionKey': testKey,
            })
          : MemorySecretBackend());
  final secrets = SecretStore(store);
  final sync = SyncController(engine, settings, secrets, clock);
  if (status != null) sync.status = status;
  final signIn = SignIn(
    engine: engine,
    settings: settings,
    secrets: secrets,
    deviceName: () async => 'Velvet on test',
  );
  final accounts = AccountService(
    engine: engine,
    settings: settings,
    secrets: secrets,
    sync: sync,
    signIn: signIn,
    clock: clock,
    push: push,
  );
  await tester.pumpWidget(
    _Owner(
      dispose: () {
        views.dispose();
        sync.dispose();
      },
      child: VelvetApp(
        engine: engine,
        settings: settings,
        views: views,
        sync: sync,
        clock: clock,
        secrets: secrets,
        accounts: accounts,
        signIn: signIn,
        io: io,
        platform: platform ?? FakePlatformInfo(),
        hooks: hooks,
        permissions: permissions,
        push: push,
        navigatorKey: navigatorKey,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return TestApp(
    engine,
    settings,
    views,
    sync,
    clock,
    secrets,
    store,
    accounts,
    signIn,
  );
}

/// Disposes the controllers with the tree: the test binding fails on timers
/// still pending when the tree goes away.
class _Owner extends StatefulWidget {
  const _Owner({required this.dispose, required this.child});
  final VoidCallback dispose;
  final Widget child;

  @override
  State<_Owner> createState() => _OwnerState();
}

class _OwnerState extends State<_Owner> {
  @override
  void dispose() {
    widget.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
