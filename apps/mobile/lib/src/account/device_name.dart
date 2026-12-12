import 'package:flutter/services.dart';

/// The most characters a device name has (the server's limit).
const deviceNameMax = 100;

/// The name this device's session gets: `Prio on <model>`, cut to
/// [deviceNameMax] characters; a null or blank model is "Android".
String deviceName(String? model) {
  final m = model?.trim() ?? '';
  final name = 'Prio on ${m.isEmpty ? 'Android' : m}';
  final runes = name.runes;
  return runes.length <= deviceNameMax
      ? name
      : String.fromCharCodes(runes.take(deviceNameMax));
}

/// This device's name, from the model MainActivity reports on the
/// `app.prio/tz` channel. A failure (no activity, as in a background run)
/// gives "Prio on Android".
Future<String> currentDeviceName([
  MethodChannel channel = const MethodChannel('app.prio/tz'),
]) async {
  try {
    return deviceName(await channel.invokeMethod<String>('getDeviceModel'));
  } on Object {
    return deviceName(null);
  }
}
