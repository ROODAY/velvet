// Markers the on-device tests give the host script (tool/e2e.sh), which waits
// for one before its next step, and the host's signals back. Not a test file.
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

/// Waits (up to [within]) for the host to write `e2e-host-<name>` in the
/// app's files directory (tool/e2e.sh `host_signal`) and returns what it
/// holds (it may be a secret: never print it). Null when it never came.
Future<String?> hostSignal(
  String name, {
  Duration within = const Duration(minutes: 2),
}) async {
  final dir = await getApplicationSupportDirectory();
  final f = File('${dir.path}/e2e-host-$name');
  final end = DateTime.now().add(within);
  while (DateTime.now().isBefore(end)) {
    if (f.existsSync()) {
      // The host writes it in one go; a moment for the write to land.
      await Future<void>.delayed(const Duration(milliseconds: 300));
      return f.readAsStringSync().trim();
    }
    await Future<void>.delayed(const Duration(milliseconds: 500));
  }
  return null;
}
