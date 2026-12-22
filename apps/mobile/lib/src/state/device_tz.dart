import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:timezone/timezone.dart' as tz;

import '../core/engine.dart';

/// Keeps the engine's time zone equal to the device's.
class DeviceTz {
  final EngineApi _engine;
  final Future<String> Function() _readZone;
  String? _current;
  final StreamController<void> _changed = StreamController<void>.broadcast();

  /// [initial] is the zone the engine was opened with.
  DeviceTz(this._engine, {String? initial, Future<String> Function()? readZone})
    : _current = initial,
      _readZone = readZone ?? _deviceZone;

  static Future<String> _deviceZone() async =>
      (await FlutterTimezone.getLocalTimezone()).identifier;

  /// Emits after the zone changed and was applied.
  Stream<void> get changed => _changed.stream;

  /// Calls `setTz` when the device zone differs from the last one applied.
  Future<void> apply() async {
    final zone = await _readZone();
    if (zone == _current) return;
    await _engine.setTz(zone);
    _current = zone;
    try {
      tz.setLocalLocation(tz.getLocation(zone));
    } on Object {
      // The zone database is not loaded (tests) or does not know the zone.
    }
    _changed.add(null);
  }

  /// Listens for the zone-change broadcast MainActivity forwards while running.
  void listen([
    MethodChannel channel = const MethodChannel('app.velvettasks/tz'),
  ]) {
    channel.setMethodCallHandler((call) async {
      if (call.method == 'changed') await apply();
    });
  }
}

/// The zone to open the engine with: [zone] if the timezone database knows it
/// (also made the local zone for labels), else UTC. A name the core rejects
/// would otherwise fail every boot. Needs the database loaded.
String usableZone(String zone) {
  try {
    tz.setLocalLocation(tz.getLocation(zone));
    return zone;
  } on Object {
    debugPrint('unknown device time zone, using UTC');
    try {
      tz.setLocalLocation(tz.UTC);
    } on Object {
      // Labels keep the default zone.
    }
    return 'UTC';
  }
}
