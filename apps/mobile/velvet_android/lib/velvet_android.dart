import 'package:flutter/services.dart';

/// Calls into the app's Android side. A plugin, not a channel of
/// `MainActivity`, because background engines only get plugins.
abstract final class VelvetAndroid {
  static const _channel = MethodChannel('app.velvettasks/android');

  /// Broadcasts `app.velvettasks.REPLAN` to the app at [atUtc], also in Doze
  /// and with the app closed. Replaces the one set before; null cancels it.
  /// Lost at a restart, when the periodic run takes over.
  static Future<void> replanAt(DateTime? atUtc) =>
      _channel.invokeMethod('replanAt', {'at': atUtc?.millisecondsSinceEpoch});
}
