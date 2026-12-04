import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/main.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/key_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/state/views.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_engine.dart';
import 'fakes.dart';

/// 2026-12-04 10:00 UTC; the test zone is UTC.
final testNow = DateTime.utc(2026, 12, 4, 10);

class TestApp {
  TestApp(this.engine, this.settings, this.views, this.sync, this.clock);
  final FakeEngineApi engine;
  final AppSettings settings;
  final ViewsController views;
  final SyncController sync;
  final FakeClock clock;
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
  String? deadline,
  bool starred = false,
  bool completed = false,
  int? completedAt,
  RepeatRuleDto? repeat,
  WhenDto? next,
}) => TaskItemDto(
  id: id ?? title,
  title: title,
  details: '',
  list: list,
  when: when,
  deadline: deadline,
  starred: starred,
  completed: completed,
  completedAt: completedAt,
  repeat: repeat,
  next: next,
);

TaskNodeDto node(TaskItemDto t, [List<TaskItemDto> subs = const []]) =>
    TaskNodeDto(task: t, subtasks: subs);

ListViewDto view(
  ListSummaryDto list, {
  List<TaskNodeDto> open = const [],
  List<TaskItemDto> completed = const [],
}) => ListViewDto(list: list, open: open, completed: completed);

/// Pumps the whole app over [engine]. Scripts [FakeEngineApi] before calling.
Future<TestApp> pumpPrio(
  WidgetTester tester,
  FakeEngineApi engine, {
  DeviceMode mode = DeviceMode.local,
  SyncStatus? status,
  ThemeChoice theme = ThemeChoice.light,

  /// The stored sync key; without one a synced app never reaches the engine.
  String? syncKey,
}) async {
  tzdata.initializeTimeZones();
  tz.setLocalLocation(tz.UTC);
  SharedPreferences.setMockInitialValues({
    'mode': mode.name,
    'theme': theme.name,
  });
  final settings = await AppSettings.load();
  final clock = FakeClock(testNow);
  final views = ViewsController(engine, clock);
  final sync = SyncController(
    engine,
    settings,
    KeyStore(MemoryKeyBackend(syncKey)),
    clock,
  );
  if (status != null) sync.status = status;
  await tester.pumpWidget(
    _Owner(
      dispose: () {
        views.dispose();
        sync.dispose();
      },
      child: PrioApp(
        engine: engine,
        settings: settings,
        views: views,
        sync: sync,
        clock: clock,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return TestApp(engine, settings, views, sync, clock);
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
