// Markers the on-device tests give the host script (tool/e2e.sh), which waits
// for one before its next step. Not a test file.
import 'dart:io';

import 'package:path_provider/path_provider.dart';

/// Prints `E2E-<name>` and creates `e2e-<name>` in the app's files directory.
///
/// The host polls for the file over adb (`run-as`). The printed line alone was
/// not enough: on the CI runner `flutter test` relayed the device's output
/// only when the test ended, after the host's window had closed.
Future<void> marker(String name) async {
  // ignore: avoid_print
  print('E2E-$name');
  final dir = await getApplicationSupportDirectory();
  await File('${dir.path}/e2e-$name').create(recursive: true);
}
