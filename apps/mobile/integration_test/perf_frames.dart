// Frame timing of flings over a scrollable, shared by the perf test and its
// control. The VM-service timeline is not reachable from inside the app, so
// the engine's own frame timings are collected.
import 'dart:ui';

import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';

class FrameStats {
  FrameStats(this.build, this.raster, this.total);
  final List<double> build, raster, total;

  int get frames => build.length;
  double get avgBuild => _avg(build);
  double get avgRaster => _avg(raster);
  double get worstBuild => build.reduce((a, b) => a > b ? a : b);
  int get over16 => total.where((v) => v > 16).length;

  /// The share of frames over 16 ms (two missed vsyncs at 120 Hz).
  double get over16Rate => over16 / frames;

  /// The [p]th percentile (0–100) of total frame time, in ms.
  double totalPercentile(double p) {
    final sorted = [...total]..sort();
    final i = ((p / 100) * (sorted.length - 1)).round();
    return sorted[i];
  }

  static double _avg(List<double> v) => v.reduce((a, b) => a + b) / v.length;

  String describe() =>
      'avg_build_ms=${avgBuild.toStringAsFixed(2)} '
      'avg_raster_ms=${avgRaster.toStringAsFixed(2)} '
      'worst_build_ms=${worstBuild.toStringAsFixed(2)} '
      'p90_ms=${totalPercentile(90).toStringAsFixed(1)} '
      'p99_ms=${totalPercentile(99).toStringAsFixed(1)} '
      'frames=$frames frames_over_16ms=$over16';
}

/// A warm-up scroll, then timed flings down and up over [list].
Future<FrameStats> measureScroll(WidgetTester tester, Finder list) async {
  await tester.fling(list, const Offset(0, -2500), 4000);
  await tester.pumpAndSettle();
  await tester.fling(list, const Offset(0, 2500), 4000);
  await tester.pumpAndSettle();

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
  return FrameStats(
    [for (final t in timings) ms(t.buildDuration)],
    [for (final t in timings) ms(t.rasterDuration)],
    [for (final t in timings) ms(t.totalSpan)],
  );
}
