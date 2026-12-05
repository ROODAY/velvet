import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/state/device_tz.dart';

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
}
