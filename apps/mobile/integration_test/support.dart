import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The sync key given by `tool/e2e.sh` with the server URL swapped for the
/// one the emulator can reach. Null when no key was passed.
String? e2eKey() {
  const key = String.fromEnvironment('PRIO_KEY');
  const url = String.fromEnvironment('SYNC_URL');
  if (key.isEmpty) return null;
  if (url.isEmpty) return key;
  const prefix = 'prio1:';
  final body = key.substring(prefix.length);
  final wire =
      jsonDecode(utf8.decode(base64Url.decode(base64Url.normalize(body))))
          as Map<String, dynamic>;
  wire['u'] = url;
  final out = base64Url
      .encode(utf8.encode(jsonEncode(wire)))
      .replaceAll('=', '');
  return '$prefix$out';
}

/// The server the device syncs with in `tool/e2e.sh` runs: `SYNC_URL` (the
/// host server as the emulator reaches it), else the key's own URL. Null when
/// no key was passed.
String? e2eServer() {
  const url = String.fromEnvironment('SYNC_URL');
  final key = e2eKey();
  if (key == null) return null;
  if (url.isNotEmpty) return url;
  final body = key.substring('prio1:'.length);
  final wire =
      jsonDecode(utf8.decode(base64Url.decode(base64Url.normalize(body))))
          as Map<String, dynamic>;
  return wire['u'] as String;
}

/// For test files driven by `tool/e2e.sh` (the CLI, adb, a sync key) or
/// specific to Android: when there is no host key, or the platform is not
/// Android, registers one skipped placeholder and returns true, so a plain
/// `flutter test integration_test` (CI, iOS) passes over them.
bool skipHostDriven(String what) {
  if (e2eKey() != null && Platform.isAndroid) return false;
  testWidgets('$what (needs tool/e2e.sh on Android)', (_) async {}, skip: true);
  return true;
}
