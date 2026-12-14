import 'package:flutter/services.dart';

/// The commit this build is from, passed by CI with
/// `--dart-define=PRIO_COMMIT=<sha>`; `dev` for a local build.
const prioCommit = String.fromEnvironment('PRIO_COMMIT', defaultValue: 'dev');

/// [prioCommit] shortened to 7 characters, as git does.
String shortCommit([String commit = prioCommit]) =>
    commit.length > 7 ? commit.substring(0, 7) : commit;

/// What the Android side knows about the app and other installed apps, over
/// the `app.prio/platform` channel. Tests replace it.
class PlatformInfo {
  const PlatformInfo();

  static const _channel = MethodChannel('app.prio/platform');

  /// The app's version name (`0.7.0`) and build number (pubspec's part after
  /// `+`).
  Future<({String name, int code})> version() async {
    final v = await _channel.invokeMapMethod<String, Object?>('version');
    return (name: v!['name']! as String, code: (v['code']! as num).toInt());
  }

  /// The launcher label of [package], or null when it is not installed.
  Future<String?> appLabel(String package) =>
      _channel.invokeMethod<String>('appLabel', {'package': package});
}
