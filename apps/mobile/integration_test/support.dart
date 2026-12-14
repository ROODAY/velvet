import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/session_sync.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';

/// The setup code `tool/e2e.sh` made with `velvet pair` (its server already
/// the one the emulator reaches). Null when none was passed. A secret: never
/// print it.
///
/// It arrives base64url-encoded: on Windows `flutter` is a batch file, and
/// cmd.exe would split the code's `&`s into commands.
String? e2eCode() {
  const encoded = String.fromEnvironment('VELVET_CODE');
  if (encoded.isEmpty) return null;
  return utf8.decode(base64Url.decode(base64Url.normalize(encoded)));
}

/// The account a test signs up or signs in to by itself (`VELVET_EMAIL`,
/// `VELVET_PASSWORD`). Null when none was passed. The password is a secret.
({String email, String password})? e2eAccount() {
  const email = String.fromEnvironment('VELVET_EMAIL');
  const password = String.fromEnvironment('VELVET_PASSWORD');
  if (email.isEmpty || password.isEmpty) return null;
  return (email: email, password: password);
}

/// The host server as the emulator reaches it (`SYNC_URL`).
String e2eServer() {
  const url = String.fromEnvironment('SYNC_URL');
  expect(url, isNotEmpty, reason: 'run through tool/e2e.sh');
  return url;
}

/// For test files driven by `tool/e2e.sh` (the CLI, adb, an account) or
/// specific to Android: unless the script runs it (`VELVET_E2E=true` or a
/// setup code) on Android, registers one skipped placeholder and returns
/// true, so a plain `flutter test integration_test` (CI, iOS) passes over
/// them.
bool skipHostDriven(String what) {
  const driven = bool.fromEnvironment('VELVET_E2E');
  if ((driven || e2eCode() != null) && Platform.isAndroid) return false;
  testWidgets('$what (needs tool/e2e.sh on Android)', (_) async {}, skip: true);
  return true;
}

/// This device's name on the account's device list in e2e runs: the host
/// finds the phone's session by it.
const e2eDeviceName = 'Velvet e2e phone';

/// Answers each step of a sign-in [start]ed (then [next]) until it is done:
/// the words are saved, [choice] answers a question, [otherAccount] answers
/// "this device has tasks from another account", an upload step uploads.
/// Any other step (a key, a password, an unfinished upload) fails the test.
/// [seen] gets every step on the way, the last one included.
Future<DoneStep> answerSteps(
  Future<SignInStep> Function() start,
  Future<SignInStep> Function(SignInChoice choice) next, {
  SignInChoice? choice,
  SignInChoice? otherAccount,
  List<SignInStep>? seen,
}) async {
  var step = await start();
  for (var i = 0; i < 8; i++) {
    seen?.add(step);
    switch (step) {
      case DoneStep():
        return step;
      case WordsStep():
        step = await next(SignInChoice.wordsSaved);
      case UploadStep():
        step = await next(SignInChoice.upload);
      case QuestionStep():
        expect(choice, isNotNull, reason: 'the sign-in asked: $step');
        step = await next(choice!);
      case OtherAccountStep():
        expect(otherAccount, isNotNull, reason: 'the sign-in asked: $step');
        step = await next(otherAccount!);
      default:
        // Every step's toString is safe to print (WordsStep redacts).
        fail('the sign-in stopped at $step');
    }
  }
  fail('the sign-in never finished');
}

/// Signs this device in with a setup [code] through the app's sign-in
/// machine, on stores outside the rig (a background run's, the reminder
/// tests').
Future<DoneStep> signInWithCodeTo(
  EngineApi engine,
  AppSettings settings,
  SecretStore secrets,
  String code, {
  SignInChoice? choice,
}) {
  final s = SignIn(
    engine: engine,
    settings: settings,
    secrets: secrets,
    deviceName: () async => e2eDeviceName,
  );
  return answerSteps(() => s.redeemCode(code), s.continueWith, choice: choice);
}

/// One sync through the stored session, as the bridge reports it: for the
/// checks of `changed` and of a sync's error.
Future<SyncResultDto> syncStoredSession(
  EngineApi engine,
  AppSettings settings,
  SecretStore secrets,
) async {
  final x = await signedSession(settings, secrets);
  expect(x, isNotNull, reason: 'this device is not signed in');
  return engine.syncSession(configOf(x!));
}
