import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  // The engine is one process-wide singleton: no component may run in its own
  // process, or a background run would open a second store.
  test('manifest_has_no_android_process', () {
    final manifest = File('android/app/src/main/AndroidManifest.xml');
    expect(manifest.existsSync(), isTrue);
    final text = manifest.readAsStringSync();
    expect(RegExp(r'android:process\s*=').hasMatch(text), isFalse);
  });
}
