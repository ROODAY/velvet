import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/sync_controller.dart';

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

// ---- Task 11 stubs ----
//
// The bare-key bridge ops are gone (Task 10): Android syncs only through a
// session. Task 11 rewrites this harness on a setup code; until then these
// stubs keep the host-driven tests compiling, and fail if they run.

/// Task 11: was `EngineApi.sync` (a bare `prio1:` key); sync through a
/// session instead.
extension LegacyEngineStub on RustEngineApi {
  Future<SyncResultDto> sync(String server, String key) =>
      throw UnimplementedError('Task 11: bare-key sync was removed');
}

/// Task 11: were `SyncController.probe` and `uploadTo` (the Server → Change
/// dialog's, for a bare key).
extension LegacySyncStub on SyncController {
  Future<ServerProbeDto> probe(String server) =>
      throw UnimplementedError('Task 11: bare-key probe was removed');
  Future<void> uploadTo(String server) =>
      throw UnimplementedError('Task 11: bare-key upload was removed');
}
