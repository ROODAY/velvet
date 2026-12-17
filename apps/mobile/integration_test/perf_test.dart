// On-device performance of a big list: a synthetic 5,000-task Google Takeout
// is imported through the Settings import path (`ImportGoogle` through
// `exec`), then the first screen and a scroll are timed. The fixture is
// generated here; no real data is used. `tool/e2e.sh perf` runs it.
//
// Budgets (asserted; the numbers are printed as `E2E-PERF name=value`):
// - open_list_under_100ms: opening the big list UNCACHED (the view is fetched
//   from the engine and the first frame built) takes under 100 ms (400 ms on an emulator) (the median
//   of three opens; all three are printed). The open
//   is timed after a warm-up open of a different, also long, list so the
//   debug build's JIT has run the row code; `views.refresh()` empties the view
//   cache before each timed open. The cold first-ever open of the run is
//   printed too, with no assertion.
// - scroll_smooth: the scroll (a warm-up, then timed flings) is measured
//   five times and judged on the median run by share of frames over 16 ms,
//   the way benchmark suites judge repeated runs: one run swings too much on
//   a phone (thermal state, CPU frequency, background work). In that median
//   run the average frame build and raster times are at most 8 ms each, at
//   most 5% of frames take over 16 ms, and the worst build is under 100 ms.
//   Every run is printed, with p90/p99 frame times. Raster and jank are
//   skipped on an emulator (VELVET_EMULATOR); build is always enforced.
// Runs through `tool/e2e.sh perf` (a PROFILE build via `flutter drive`; debug
// numbers mean nothing) (which passes VELVET_PERF=true) or with
// `--dart-define=VELVET_PERF=true`; a plain `flutter test integration_test`
// skips it.
import 'dart:convert';

import 'package:flutter/foundation.dart' show kProfileMode;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:velvet/src/account/account_service.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/ui/home/held.dart';
import 'package:velvet/src/ui/home/list_page.dart';
import 'package:velvet/src/ui/scope.dart';
import 'package:velvet/src/ui/theme.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/clock.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
import 'package:velvet/src/state/views.dart';

import 'perf_frames.dart';
import 'rig.dart';
import 'test_log.dart';

const _taskCount = 5000;

/// Set by tool/e2e.sh when the device is an emulator (ro.kernel.qemu).
const _emulator = bool.fromEnvironment('VELVET_EMULATOR');

/// A list at least this long builds through the lazy path.
const _longList = 150;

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
    rig.secrets,
    const Clock(),
  );
  final signIn = SignIn(
    engine: rig.engine,
    settings: rig.settings,
    secrets: rig.secrets,
    deviceName: () async => 'Velvet on perf',
  );
  final accounts = AccountService(
    engine: rig.engine,
    settings: rig.settings,
    secrets: rig.secrets,
    sync: sync,
    signIn: signIn,
  );
  await tester.pumpWidget(
    MaterialApp(
      theme: buildTheme(Brightness.light, null),
      home: VelvetScope(
        engine: rig.engine,
        settings: rig.settings,
        views: views,
        sync: sync,
        clock: const Clock(),
        secrets: rig.secrets,
        accounts: accounts,
        signIn: signIn,
        held: HeldController(),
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
  if (!kProfileMode) {
    // Debug numbers mean nothing: the budgets never run in debug.
    testWidgets(
      'perf needs a profile build: run tool/e2e.sh perf',
      (_) async {},
      skip: true,
    );
    return;
  }
  if (!const bool.fromEnvironment('VELVET_PERF')) {
    testWidgets(
      'perf (run with tool/e2e.sh perf or --dart-define=VELVET_PERF=true)',
      (_) async {},
      skip: true,
    );
    return;
  }

  // `flutter drive` has no --plain-name: VELVET_PERF_ONLY picks one test (the
  // engine is one per process), empty runs both.
  const only = String.fromEnvironment('VELVET_PERF_ONLY');

  loggedTestWidgets(
    'open_list_under_100ms',
    skip: only.isNotEmpty && only != 'open',
    (tester) async {
      final rig = await _bootWithFixture();
      final home = rig.view();
      final other = rig.view(const ListKeyDto.named('Errands'));
      expect(home.open.length + home.completed.length, greaterThan(4000));
      // The warm-up list is long too, so it runs the lazy list's code.
      expect(other.open.length, greaterThan(_longList));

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

      final opens = [
        await openUncached(),
        await openUncached(),
        await openUncached(),
      ];
      final median = ([...opens]..sort())[1];
      // ignore: avoid_print
      print(
        'E2E-PERF listView_ms=$viewMs open_list_uncached_ms=$opens '
        'median=$median rows=${home.open.length}',
      );
      expect(find.text('My Tasks'), findsWidgets);
      // The budget is for a phone. A CI emulator shares a busy runner's CPU
      // and took about 145 ms, so it gets a looser bound that still catches
      // a real regression (an uncached open is O(rows) work).
      expect(
        median,
        lessThan(_emulator ? 400 : 100),
        reason: 'uncached opens took $opens ms',
      );
      binding.reportData ??= {};
      binding.reportData!['open_list_ms'] = median;
    },
  );

  loggedTestWidgets('scroll_smooth', skip: only.isNotEmpty && only != 'scroll', (
    tester,
  ) async {
    final rig = await _bootWithFixture();
    await _pumpPages(tester, rig, ValueNotifier(const ListKeyDto.myTasks()));
    await tester.pumpAndSettle();
    final list = find.byType(Scrollable).first;
    expect(list, findsOneWidget);

    const runs = 5;
    final all = <FrameStats>[];
    for (var i = 0; i < runs; i++) {
      final r = await measureScroll(tester, list);
      all.add(r);
      // ignore: avoid_print
      print('E2E-PERF scroll_run=${i + 1} ${r.describe()}');
    }
    final byJank = [...all]
      ..sort((a, b) => a.over16Rate.compareTo(b.over16Rate));
    final f = byJank[runs ~/ 2];
    final build = f.avgBuild, raster = f.avgRaster;
    final worstBuild = f.worstBuild;
    // ignore: avoid_print
    print(
      'E2E-PERF scroll median_of=$runs ${f.describe()} emulator=$_emulator',
    );
    binding.reportData ??= {};
    binding.reportData!['scroll_avg_build_ms'] = build;
    expect(build, lessThanOrEqualTo(8.0), reason: 'average build $build ms');
    // The emulator's software renderer sets a raster floor of about 25 ms per
    // full frame whatever is drawn (see perf_control_test.dart), so raster and
    // jank are enforced on physical devices only; build stays enforced.
    if (_emulator) {
      // ignore: avoid_print
      print('E2E-PERF raster/jank assertions skipped: emulator');
    } else {
      expect(
        raster,
        lessThanOrEqualTo(8.0),
        reason: 'average raster $raster ms',
      );
      expect(
        f.over16,
        lessThanOrEqualTo(f.frames * 0.05),
        reason: '${f.over16} of ${f.frames} frames over 16 ms',
      );
    }
    expect(worstBuild, lessThan(100.0), reason: 'worst build $worstBuild ms');
  });
}
