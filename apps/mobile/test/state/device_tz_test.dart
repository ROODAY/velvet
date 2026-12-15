import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/state/device_tz.dart';
import 'package:timezone/data/latest.dart' as tzdata;

import '../support/fake_engine.dart';

void main() {
  test('apply calls setTz only when the zone changed', () async {
    final engine = FakeEngineApi();
    var zone = 'America/Los_Angeles';
    final tz = DeviceTz(
      engine,
      initial: 'America/Los_Angeles',
      readZone: () async => zone,
    );
    await tz.apply();
    expect(engine.calls.where((c) => c.startsWith('setTz')), isEmpty);
    zone = 'Asia/Tokyo';
    await tz.apply();
    await tz.apply();
    expect(engine.calls.where((c) => c.startsWith('setTz')), [
      'setTz:Asia/Tokyo',
    ]);
  });

  test('changed emits once per applied zone change', () async {
    final engine = FakeEngineApi();
    var zone = 'America/Los_Angeles';
    final tz = DeviceTz(
      engine,
      initial: 'America/Los_Angeles',
      readZone: () async => zone,
    );
    var n = 0;
    tz.changed.listen((_) => n++);
    await tz.apply();
    zone = 'Asia/Tokyo';
    await tz.apply();
    await tz.apply();
    await Future<void>.delayed(Duration.zero);
    expect(n, 1);
  });

  test('usableZone falls_back_to_utc_for_an_unknown_name', () {
    tzdata.initializeTimeZones();
    expect(usableZone('Asia/Tokyo'), 'Asia/Tokyo');
    expect(usableZone('Not/AZone'), 'UTC');
  });
}
