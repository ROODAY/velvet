// On-device performance of a big list: a synthetic 5,000-task Google Takeout
// is imported through the Settings import path (`ImportGoogle` through
// `exec`), then the first screen and a scroll are timed. The fixture is
// generated here; no real data is used. `tool/e2e.sh perf` runs it.
//
// Budgets (asserted; the numbers are printed as `E2E-PERF name=value`):
// - open_list_under_100ms: opening the big list UNCACHED (the view is fetched
//   from the engine and the first frame built) takes under 100 ms. The open
//   is timed after a warm-up open of a different, also long, list so the
//   debug build's JIT has run the row code; `views.refresh()` empties the view
//   cache before each timed open. The cold first-ever open of the run is
//   printed too, with no assertion.
// - scroll_smooth: over a scroll after a warm-up scroll, the average frame
//   build and raster times are at most 8 ms each, at most 5% of frames take
//   over 16 ms, and the worst build is under 100 ms.
// Runs through `tool/e2e.sh perf` (a PROFILE build via `flutter drive`; debug
// numbers mean nothing) (which passes PRIO_PERF=true) or with
// `--dart-define=PRIO_PERF=true`; a plain `flutter test integration_test`
// skips it.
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

/// A Takeout `Tasks.json` with [n] tasks: eleven twelfths in "My Tasks" (every 20th a
/// subtask, a tenth completed, some starred, dated, with notes) and the rest
/// in "Errands". Ids are synthetic.
String takeoutFixture(int n) {
  final home = <Map<String, Object?>>[];
  final errands = <Map<String, Object?>>[];
  for (var i = 0; i < n; i++) {
    final inHome = i % 12 != 11;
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
  if (!const bool.fromEnvironment('PRIO_PERF')) {
    testWidgets(
      'perf (run with tool/e2e.sh perf or --dart-define=PRIO_PERF=true)',
      (_) async {},
      skip: true,
    );
    return;
  }

  // `flutter drive` has no --plain-name: PRIO_PERF_ONLY picks one test (the
  // engine is one per process), empty runs both.
  const only = String.fromEnvironment('PRIO_PERF_ONLY');

  testWidgets(
    'open_list_under_100ms',
    skip: only.isNotEmpty && only != 'open',
    (tester) async {
      final rig = await _bootWithFixture();
      final home = rig.view();
      final other = rig.view(const ListKeyDto.named('Errands'));
      expect(home.open.length + home.completed.length, greaterThan(4000));
      // The warm-up list is long too, so it runs the lazy list's code.
      expect(other.open.length, greaterThan(150));

      final sw = Stopwatch()..start();
      rig.view();
      final viewMs = sw.elapsedMilliseconds;

      // Cold: the first open of the run (theme, scope, JIT). Printed only.
      final shown = ValueNotifier<ListKeyDto>(
        const ListKeyDto.named('Errands'),
      );
      sw
        ..reset()
        ..start();
      final views = await _pumpPages(tester, rig, shown);
      await tester.pump();
      sw.stop();
      // ignore: avoid_print
      print('E2E-PERF open_list_cold_first_ms=${sw.elapsedMilliseconds}');

      // Warm, uncached: empty the view cache, then open the big list.
      Future<int> openUncached() async {
        shown.value = const ListKeyDto.named('Errands');
        views.refresh();
        await tester.pump();
        sw
          ..reset()
          ..start();
        shown.value = const ListKeyDto.myTasks();
        await tester.pump();
        sw.stop();
        return sw.elapsedMilliseconds;
      }

      final first = await openUncached();
      final second = await openUncached();
      // ignore: avoid_print
      print(
        'E2E-PERF listView_ms=$viewMs open_list_uncached_ms=$first '
        'open_list_uncached_again_ms=$second rows=${home.open.length}',
      );
      expect(find.text('My Tasks'), findsWidgets);
      expect(first, lessThan(100), reason: 'uncached open took $first ms');
      expect(second, lessThan(100), reason: 'uncached open took $second ms');
      binding.reportData ??= {};
      binding.reportData!['open_list_ms'] = first;
    },
  );

  testWidgets('scroll_smooth', skip: only.isNotEmpty && only != 'scroll', (
    tester,
  ) async {
    final rig = await _bootWithFixture();
    await _pumpPages(tester, rig, ValueNotifier(const ListKeyDto.myTasks()));
    await tester.pumpAndSettle();
    final list = find.byType(Scrollable).first;
    expect(list, findsOneWidget);

    // Warm-up scroll (JIT, caches); not timed.
    await tester.fling(list, const Offset(0, -2500), 4000);
    await tester.pumpAndSettle();
    await tester.fling(list, const Offset(0, 2500), 4000);
    await tester.pumpAndSettle();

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
    expect(build, lessThanOrEqualTo(8.0), reason: 'average build $build ms');
    expect(raster, lessThanOrEqualTo(8.0), reason: 'average raster $raster ms');
    expect(
      over.length,
      lessThanOrEqualTo(timings.length * 0.05),
      reason: '${over.length} of ${timings.length} frames over 16 ms',
    );
    expect(worstBuild, lessThan(100.0), reason: 'worst build $worstBuild ms');
  });
}
