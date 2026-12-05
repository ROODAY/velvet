import 'dart:async';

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
  void listen([MethodChannel channel = const MethodChannel('app.prio/tz')]) {
    channel.setMethodCallHandler((call) async {
      if (call.method == 'changed') await apply();
    });
  }
}
