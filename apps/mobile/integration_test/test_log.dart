// Each on-device test's start and end, written to the device log (logcat) as
// they happen. `flutter test` relays a device's results to the host only when
// the run ends, so after a hang these lines are what names the test. Not a
// test file.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';

/// [testWidgets] that prints `E2E-TEST start <description>` before the body
/// and `E2E-TEST end <description>` when the test is torn down (pass or fail).
///
/// The lines go to the root zone's print, which is the device log, not to the
/// test's own print capture.
///
/// On a device (a live binding) a test has no time limit unless it is given a
/// [timeout] here: the binding's default is `Timeout.none`, and a library
/// `@Timeout` annotation is not applied there.
void loggedTestWidgets(
  String description,
  WidgetTesterCallback callback, {
  bool? skip,
  Timeout? timeout,
}) {
  testWidgets(
    description,
    (tester) async {
      _log('start $description');
      addTearDown(() => _log('end $description'));
      await callback(tester);
    },
    skip: skip,
    timeout: timeout,
  );
}

void _log(String line) => Zone.root.print('E2E-TEST $line');
