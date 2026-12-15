import 'dart:io';

import 'package:flutter/foundation.dart';

import 'account/signin.dart';

/// Only when built with `--dart-define=VELVET_E2E_SIGNIN=true` (never set for releases, so the compiler drops it): signs in
/// at the start with the setup code in `e2e-setup-code` in [dir], if there is one. `tool/e2e.sh instant_sync` drives the
/// real app from outside, and typing into a slow emulator loses text. The code is a secret: its file is removed before it
/// is used, and only the kind of the outcome is logged.
Future<void> signInForE2e(
  Future<SignInStep> Function(String code) redeem,
  Directory dir,
) async {
  final file = File('${dir.path}/e2e-setup-code');
  if (!file.existsSync()) return;
  final code = file.readAsStringSync().trim();
  file.deleteSync();
  try {
    final step = await redeem(code);
    debugPrint('e2e sign-in: ${step.runtimeType}');
  } on Object catch (e) {
    debugPrint('e2e sign-in failed: ${e.runtimeType}');
  }
}
