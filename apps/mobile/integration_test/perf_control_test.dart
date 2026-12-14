// Control for the scroll perf test: a bare Scaffold with a ListView.builder of
// plain 72 dp ColoredBoxes, scrolled with the same flings and timing code. It
// shows the renderer's floor on the device (an emulator's software GPU costs
// about the same per frame whatever is drawn). Prints `E2E-PERF control ...`;
// asserts nothing. Gated by VELVET_PERF like perf_test.dart.
@Timeout(Duration(minutes: 5))
library;

import 'package:flutter/foundation.dart' show kProfileMode;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'perf_frames.dart';
import 'test_log.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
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
    testWidgets('perf control (needs VELVET_PERF)', (_) async {}, skip: true);
    return;
  }
  loggedTestWidgets('control_scroll_floor', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ListView.builder(
            itemCount: 5000,
            itemBuilder: (_, i) => ColoredBox(
              color: i.isEven
                  ? const Color(0xFFEEEEF6)
                  : const Color(0xFFF6F6FA),
              child: const SizedBox(height: 72),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final f = await measureScroll(tester, find.byType(Scrollable).first);
    // ignore: avoid_print
    print('E2E-PERF control ${f.describe()}');
  });
}
