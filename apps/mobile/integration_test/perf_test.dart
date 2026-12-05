// On-device performance of a big list: a synthetic 5,000-task Google Takeout
// is imported through the Settings import path (`ImportGoogle` through
// `exec`), then the first screen and a scroll are timed. The fixture is
// generated here; no real data is used. `tool/e2e.sh perf` runs it.
//
// Budgets: the list opens (listView plus the first frame) in 100 ms (the
// first open of a run, which includes the debug build's JIT, gets the
// tolerance below). While
// scrolling, the average frame build and raster times stay within one frame
// (16 ms) times PERF_TOLERANCE, which absorbs the emulator and the debug
// build the integration tests run in (default 4; pass --dart-define to
// change). Every number is printed as `E2E-PERF name=value`.
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:prio/src/ui/home/list_page.dart';
import 'package:prio/src/ui/scope.dart';
import 'package:prio/src/ui/theme.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/clock.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/state/views.dart';

import 'rig.dart';

const _taskCount = 5000;
const _tolerance = int.fromEnvironment('PERF_TOLERANCE', defaultValue: 4);

/// A Takeout `Tasks.json` with [n] tasks: all but twenty in "My Tasks" (every 20th a
/// subtask, a tenth completed, some starred, dated, with notes) and twenty
/// in "Errands". Ids are synthetic.
String takeoutFixture(int n) {
  final home = <Map<String, Object?>>[];
  final errands = <Map<String, Object?>>[];
  for (var i = 0; i < n; i++) {
    final inHome = i % 250 != 249;
    final done = i % 10 == 3;
    final day = 1 + i % 27;
    final task = <String, Object?>{
      'kind': 'tasks#task',
      'id': 'perf-$i',
      'title': 'Task number $i of the synthetic fixture',
      'status': done ? 'completed' : 'needsAction',
      'updated': '2026-01-04T09:00:00.000Z',
      'created': '2026-01-01T08:00:00.000Z',
      if (done) 'completed': '2026-01-03T12:00:00.000Z',
      if (i % 4 == 0) 'notes': 'Notes for task $i',
      if (i % 7 == 0) ...{'starred': true, 'star_time': '2026-01-02T07:30:15Z'},
      if (i % 3 == 0)
        'scheduled_time': [
          {
            'current': true,
            'start':
                '2026-02-${day.toString().padLeft(2, '0')}T${i % 2 == 0 ? '00:00:00' : '15:30:00'}Z',
          },
        ],
      if (inHome && i % 20 == 5 && i > 20) 'parent': 'perf-${i - 5}',
      'position': i.toString().padLeft(20, '0'),
    };
    (inHome ? home : errands).add(task);
  }
  return jsonEncode({
    'kind': 'tasks#taskLists',
    'items': [
      {
        'kind': 'tasks#tasks',
        'id': 'perf-home',
        'title': 'My Tasks',
        'items': home,
      },
      {
        'kind': 'tasks#tasks',
        'id': 'perf-errands',
        'title': 'Errands',
        'items': errands,
      },
    ],
  });
}

/// The page of a list inside the app's theme and scope; [shown] picks which.
Future<ViewsController> _pumpPages(
  WidgetTester tester,
  Rig rig,
  ValueNotifier<ListKeyDto> shown,
) async {
  final views = ViewsController(rig.engine, const Clock());
  final sync = SyncController(
    rig.engine,
    rig.settings,
    rig.keys,
    const Clock(),
  );
  await tester.pumpWidget(
    MaterialApp(
      theme: buildTheme(Brightness.light, null),
      home: PrioScope(
        engine: rig.engine,
        settings: rig.settings,
        views: views,
        sync: sync,
        clock: const Clock(),
        keys: rig.keys,
        child: Scaffold(
          body: ValueListenableBuilder<ListKeyDto>(
            valueListenable: shown,
            builder: (_, key, _) => ListPage(key, key: ValueKey(key)),
          ),
        ),
      ),
    ),
  );
  return views;
}

Future<Rig> _bootWithFixture() async {
  final rig = await bootRig();
  rig.settings.mode = DeviceMode.local;
  final json = takeoutFixture(_taskCount);
  final sw = Stopwatch()..start();
  final out = await rig.engine.exec(CommandDto.importGoogle(json: json));
  sw.stop();
  final report = (out as CommandOutputDto_Import).field0;
  expect(report.tasksCreated, _taskCount);
  // ignore: avoid_print
  print(
    'E2E-PERF import_ms=${sw.elapsedMilliseconds} '
    'tasks=${report.tasksCreated} lists=${report.listsCreated}',
  );
  return rig;
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('open_list_under_100ms', (tester) async {
    final rig = await _bootWithFixture();
    final home = rig.view();
    expect(home.open.length + home.completed.length, greaterThan(3000));

    // The engine's view alone.
    final sw = Stopwatch()..start();
    rig.view();
    final viewMs = sw.elapsedMilliseconds;

    // The page of the small list is up (warm: theme, scope, first build);
    // opening My Tasks is then listView plus its first frame.
    final shown = ValueNotifier<ListKeyDto>(const ListKeyDto.named('Errands'));
    await _pumpPages(tester, rig, shown);
    await tester.pump();
    sw
      ..reset()
      ..start();
    shown.value = const ListKeyDto.myTasks();
    await tester.pump();
    sw.stop();
    final totalMs = sw.elapsedMilliseconds;
    // ignore: avoid_print
    print(
      'E2E-PERF listView_ms=$viewMs open_list_ms=$totalMs '
      'rows=${home.open.length}',
    );
    // Again, now that the row code has run: Errands, then My Tasks.
    shown.value = const ListKeyDto.named('Errands');
    await tester.pump();
    sw
      ..reset()
      ..start();
    shown.value = const ListKeyDto.myTasks();
    await tester.pump();
    sw.stop();
    final againMs = sw.elapsedMilliseconds;
    // ignore: avoid_print
    print('E2E-PERF open_list_again_ms=$againMs');
    expect(find.text('My Tasks'), findsWidgets);
    // Steady state meets the budget; the very first open also pays the debug
    // build's JIT, so it gets the emulator tolerance.
    expect(againMs, lessThan(100), reason: 'open_list took $againMs ms');
    expect(
      totalMs,
      lessThan(100 * _tolerance),
      reason: 'first open $totalMs ms',
    );
    binding.reportData ??= {};
    binding.reportData!['open_list_ms'] = againMs;
  });

  testWidgets('scroll_smooth', (tester) async {
    final rig = await _bootWithFixture();
    await _pumpPages(tester, rig, ValueNotifier(const ListKeyDto.myTasks()));
    await tester.pumpAndSettle();
    final list = find.byType(Scrollable).first;
    expect(list, findsOneWidget);

    // Frame timings from the engine (the VM-service timeline is not reachable
    // from inside the app, so no traceAction).
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> t) => timings.addAll(t);
    SchedulerBinding.instance.addTimingsCallback(collect);
    for (var i = 0; i < 6; i++) {
      await tester.fling(list, const Offset(0, -2500), 4000);
      await tester.pumpAndSettle();
    }
    for (var i = 0; i < 3; i++) {
      await tester.fling(list, const Offset(0, 2500), 4000);
      await tester.pumpAndSettle();
    }
    // The engine reports timings in batches.
    await Future<void>.delayed(const Duration(seconds: 3));
    SchedulerBinding.instance.removeTimingsCallback(collect);
    expect(timings, isNotEmpty, reason: 'no frames were timed');

    double ms(Duration d) => d.inMicroseconds / 1000;
    double avg(Iterable<double> v) => v.reduce((a, b) => a + b) / v.length;
    final builds = [for (final t in timings) ms(t.buildDuration)];
    final rasters = [for (final t in timings) ms(t.rasterDuration)];
    final build = avg(builds);
    final raster = avg(rasters);
    final worstBuild = builds.reduce((a, b) => a > b ? a : b);
    final over = [
      for (final t in timings) ms(t.totalSpan),
    ].where((v) => v > 16);
    // ignore: avoid_print
    print(
      'E2E-PERF scroll avg_build_ms=${build.toStringAsFixed(2)} '
      'avg_raster_ms=${raster.toStringAsFixed(2)} '
      'worst_build_ms=${worstBuild.toStringAsFixed(2)} '
      'frames=${timings.length} frames_over_16ms=${over.length}',
    );
    binding.reportData ??= {};
    binding.reportData!['scroll_avg_build_ms'] = build;
    expect(
      build,
      lessThanOrEqualTo(16.0 * _tolerance),
      reason: 'average build $build ms',
    );
    expect(
      raster,
      lessThanOrEqualTo(16.0 * _tolerance),
      reason: 'average raster $raster ms',
    );
  });
}
