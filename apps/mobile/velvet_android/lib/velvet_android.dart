import 'package:flutter/services.dart';

/// Calls into the app's Android side. A plugin, not a channel of
/// `MainActivity`, because background engines only get plugins.
abstract final class VelvetAndroid {
  static const _channel = MethodChannel('app.velvettasks/android');

  /// Broadcasts `app.velvettasks.REPLAN` to the app at [atUtc], also in Doze
  /// and with the app closed. Replaces the one set before; null cancels it.
  /// Lost at a restart, after which the app replans.
  static Future<void> replanAt(DateTime? atUtc) =>
      _channel.invokeMethod('replanAt', {'at': atUtc?.millisecondsSinceEpoch});

  /// Draws the app's home screen widgets again.
  static Future<void> refreshWidgets() =>
      _channel.invokeMethod('refreshWidgets');

  /// The completions tapped in widgets that no [widgetTapDone] was called for.
  static Future<List<String>> widgetTaps() async =>
      await _channel.invokeListMethod<String>('widgetTaps') ?? const [];

  /// The completion tapped in a widget as [key] has been dealt with: its row is
  /// drawn as the widget's data has it again.
  static Future<void> widgetTapDone(String key) =>
      _channel.invokeMethod('widgetTapDone', {'key': key});

  /// The link of the widget tap that opened the app, once; null without one.
  static Future<String?> takeOpened() => _channel.invokeMethod('takeOpened');

  /// Calls [f] when a widget tap reaches the running app ([takeOpened] has the
  /// link).
  static void onOpened(void Function() f) =>
      _channel.setMethodCallHandler((call) async {
        if (call.method == 'opened') f();
      });
}
