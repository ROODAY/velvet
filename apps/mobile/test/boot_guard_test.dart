import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/boot_guard.dart';
import 'package:velvet/src/util/bounded.dart';

void main() {
  test('a_bootstrap_step_that_times_out_shows_the_error_app', () {
    fakeAsync((fa) {
      final shown = <Widget>[];
      final lines = <String>[];
      guardedBoot(
        () => bounded<void>(
          'fake step',
          Completer<void>().future,
          const Duration(seconds: 5),
          log: lines.add,
        ),
        show: shown.add,
        log: lines.add,
      );
      fa.elapse(const Duration(seconds: 6));
      fa.flushMicrotasks();
      expect(shown.single, isA<BootErrorApp>());
      expect(lines.join('\n'), contains('boot failed: fake step timed out'));
    });
  });

  test('only_the_step_name_is_logged_for_other_failures', () async {
    final lines = <String>[];
    await guardedBoot(
      () async => throw StateError('secret detail'),
      show: (_) {},
      log: lines.add,
    );
    expect(lines.join(), contains('StateError'));
    expect(lines.join(), isNot(contains('secret')));
  });

  testWidgets('try_again_runs_the_bootstrap_again', (tester) async {
    var runs = 0;
    Widget? shown;
    Future<void> boot() async {
      runs++;
      if (runs == 1) throw TimeoutException('fake step timed out');
    }

    await guardedBoot(boot, show: (w) => shown = w);
    expect(runs, 1);
    await tester.pumpWidget(shown!);
    expect(find.text("Velvet couldn't start"), findsOneWidget);
    shown = null;
    await tester.tap(find.text('Try again'));
    await tester.pump();
    expect(runs, 2);
    expect(shown, isNull, reason: 'the second boot worked');
  });
}
